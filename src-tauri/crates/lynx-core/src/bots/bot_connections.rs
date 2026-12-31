//! Inbound connector rules owned by the person. Every webhook is received directly by this
//! process over loopback HTTP; publishing that one route through the owner's own tunnel or
//! proxy is outside Lynx. External payloads never become bot instructions or commands: the
//! first action is a receipt in the bot's inbox. Stored row tokens are signing secrets kept
//! in the private connections file, never passed to an agent or included in a bot's home.
use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use hyper::StatusCode;
use serde::{Deserialize, Serialize};
use specta::Type;
use url::Url;

use super::bot_folder::BotFolder;
use super::bot_triggers::{BotTriggers, TriggerSource};
use super::trigger_refusal::Refused;
use super::trigger_webhook_receiver as receiver;

const MAX_CONNECTIONS: usize = 24;
const MAX_STORE: u64 = 512 * 1024;
const INCARNATION_FILE: &str = ".connections-owner";
const INCARNATION_LEN: usize = 32;
const MISSING_CONNECTION: Refused = Refused("Connection not found.");
const LEGACY_RECONFIGURE: Refused = Refused(
    "This webhook used the former relay, which Lynx no longer contacts. Remove it and create a new local webhook, then update the sender.",
);

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionKind {
    Generic,
    Github,
    GithubEvents,
}

impl ConnectionKind {
    fn signing_version(self) -> Option<u8> {
        match self {
            // Generic senders sign "<timestamp>.<body>"; GitHub signs the raw body only.
            Self::Generic => Some(receiver::TIMESTAMPED),
            Self::Github | Self::GithubEvents => None,
        }
    }
}

#[derive(Clone, Deserialize, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDelivery {
    pub id: u32,
    pub at: u32,
    pub kind: DeliveryKind,
    pub run_id: Option<String>,
}

#[derive(Clone, Copy, Deserialize, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DeliveryKind {
    Test,
    Received,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionView {
    pub id: String,
    // Preserved only so rows written by the former relay build still load. New local
    // webhooks store an empty value here and nothing ever contacts it.
    #[serde(default)]
    pub relay: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_url: Option<String>,
    pub kind: ConnectionKind,
    // Older local profiles omit this field (body-only signing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing_version: Option<u8>,
    pub repo: String,
    pub enabled: bool,
    pub tested: bool,
    pub recent: Vec<ConnectionDelivery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_repository_access: Option<bool>,
    // True for preserved relay-era rows: shown locally, never enabled or contacted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_reconfiguration: Option<bool>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Connection {
    bot: String,
    // Slugs are reusable. Older draft entries without a marker must never transfer on reuse.
    #[serde(default)]
    incarnation: String,
    token: String,
    #[serde(default)]
    generation: u64,
    view: ConnectionView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shared_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    github_grant: Option<GitEventGrant>,
}

#[derive(Deserialize, Type, Serialize, Clone)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ConnectionAction {
    List,
    // Creates one paused local webhook. `repo` is owner/repository for `github`;
    // `repository_id` selects the bot's grant for `githubEvents`. `public_origin`
    // is an optional HTTPS origin used only to build the URL shown for copying.
    Create {
        kind: ConnectionKind,
        repo: String,
        repository_id: String,
        public_origin: String,
    },
    ReusableGitHubEvents {
        repository_id: String,
    },
    AttachGitHubEvents {
        source_id: String,
        repository_id: String,
    },
    Test {
        id: String,
    },
    SetEnabled {
        id: String,
        enabled: bool,
    },
    Rotate {
        id: String,
    },
    Remove {
        id: String,
    },
    Refresh {
        id: String,
    },
}

#[derive(Serialize, Type, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionUpdate {
    pub connections: Vec<ConnectionView>,
    pub signing_secret: Option<String>,
}

/// Minimal cached source identity for verification without filesystem access.
#[derive(Clone)]
struct DirectCached {
    secret: Arc<str>,
    version: Option<u8>,
}

/// One bot connection (an owner source or a shared alias) behind a received local webhook.
#[derive(Clone)]
pub struct DirectRecipient {
    pub connection_id: String,
    pub bot: String,
    pub owner: String,
    pub kind: ConnectionKind,
    pub repo: String,
    pub active: bool,
    pub grant_repository: Option<u64>,
}

/// The grant of the official GitHub connection a `githubEvents` webhook is bound to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitEventGrant {
    pub account_id: String,
    pub selector: String,
    pub generation: String,
    pub repository: u64,
    pub name: String,
}

/// What the official GitHub connection says of those grants. Only the desktop has one.
pub trait HookGrants: Send + Sync {
    fn webhook_grant(&self, owner: &str, selector: &str) -> Result<GitEventGrant, String>;
    fn owns_webhook(&self, bot: &str, owner: &str) -> bool;
    fn valid_webhook_grant(&self, owner: &str, grant: &GitEventGrant) -> bool;
}

type ConnectionsChanged = Arc<dyn Fn(&str) + Send + Sync>;

/// Outcome of checking a direct webhook signature against the in-memory cache, before any
/// admission slot or the store lock is taken.
pub enum DirectPrecheck {
    Unknown,
    BadSignature,
    Ready,
}

/// What a new local webhook is created from; grouped so creation stays one call.
pub struct NewLocalWebhook<'a> {
    pub kind: ConnectionKind,
    pub repo: &'a str,
    pub github_grant: Option<GitEventGrant>,
    pub public_origin: &'a str,
}

pub struct BotConnections {
    path: PathBuf,
    access: Mutex<()>,
    // Loaded before listening, then replaced only after a successful save under access.
    direct: Mutex<HashMap<String, DirectCached>>,
    changed: OnceLock<ConnectionsChanged>,
    catalog: OnceLock<Arc<dyn HookGrants>>,
    /// A host has no official GitHub connection: a GitHub webhook names its repository.
    typed_repository: bool,
    loopback: ureq::Agent,
}

impl BotConnections {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            access: Mutex::new(()),
            direct: Mutex::new(HashMap::new()),
            changed: OnceLock::new(),
            catalog: OnceLock::new(),
            typed_repository: false,
            loopback: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(5)))
                .proxy(None)
                .max_redirects(0)
                .http_status_as_error(false)
                .build()
                .new_agent(),
        }
    }

    /// For a host: see `typed_repository`.
    pub fn without_grants(path: PathBuf) -> Self {
        Self {
            typed_repository: true,
            ..Self::new(path)
        }
    }

    pub fn set_catalog(&self, catalog: Arc<dyn HookGrants>) {
        let _ = self.catalog.set(catalog);
    }

    pub fn catalog_changed(&self) {
        let bots: Vec<_> = self
            .access
            .lock()
            .ok()
            .and_then(|_lock| self.load().ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|row| row.github_grant.is_some())
            .map(|row| row.bot)
            .collect();
        for bot in bots {
            self.notify_changed(&bot);
        }
    }

    fn webhook_grant(&self, owner: &str, selector: &str) -> Result<GitEventGrant, Refused> {
        self.catalog
            .get()
            .and_then(|catalog| catalog.webhook_grant(owner, selector).ok())
            .ok_or(Refused("Grant this bot access to that repository first."))
    }

    fn live_hook_owner(&self, source: &Connection) -> bool {
        self.catalog
            .get()
            .is_some_and(|catalog| catalog.owns_webhook(&source.bot, &source.incarnation))
    }

    fn resolve(&self, rows: &[Connection], row: &Connection) -> Connection {
        let mut current = row.clone();
        if let Some(ref shared) = row.shared_id {
            current.view.shared = Some(true);
            if let Some(source) = rows.iter().find(|source| {
                source.shared_id.is_none()
                    && source.view.kind == ConnectionKind::GithubEvents
                    && source.view.id == *shared
                    && source.view.repo == row.view.repo
                    && self.live_hook_owner(source)
            }) {
                current.token.clone_from(&source.token);
                current.view.url.clone_from(&source.view.url);
                current.view.local_url.clone_from(&source.view.local_url);
                current.view.signing_version = source.view.signing_version;
                current.view.enabled = source.view.enabled;
                current.view.tested = source.view.tested;
                current.view.recent.clone_from(&source.view.recent);
                current.generation = source.generation;
            } else {
                current.view.enabled = false;
                current.view.tested = false;
            }
        }
        if let Some(grant) = &row.github_grant
            && !self
                .catalog
                .get()
                .is_some_and(|catalog| catalog.valid_webhook_grant(&row.incarnation, grant))
        {
            current.view.enabled = false;
            current.view.needs_repository_access = Some(true);
        }
        if current.view.local_url.is_none() {
            // A preserved relay-era row stays visible for reconfiguration but can never
            // receive, enable delivery, or be silently treated as a local route.
            current.view.enabled = false;
            current.view.needs_reconfiguration = Some(true);
        }
        current
    }

    fn views(
        &self,
        rows: Vec<Connection>,
        bot: &str,
        owner: &str,
        port: Option<u16>,
    ) -> Vec<ConnectionView> {
        let effective = rows
            .iter()
            .filter(|row| row.matches_bot(bot, owner))
            .map(|row| self.resolve(&rows, row))
            .collect();
        views(effective, bot, owner, port)
    }

    fn reusable<'a>(
        &'a self,
        rows: &'a [Connection],
        owner: &'a str,
        grant: &'a GitEventGrant,
    ) -> impl Iterator<Item = &'a Connection> {
        rows.iter().filter(move |row| {
            row.shared_id.is_none()
                && row.view.kind == ConnectionKind::GithubEvents
                && self.live_hook_owner(row)
                && row.view.repo.eq_ignore_ascii_case(&grant.name)
                && row
                    .github_grant
                    .as_ref()
                    .is_none_or(|source| source.repository == grant.repository)
                && !rows.iter().any(|link| {
                    link.incarnation == owner
                        && (link.view.id == row.view.id
                            || link.shared_id.as_ref() == Some(&row.view.id))
                })
        })
    }

    fn notify_shared(&self, id: &str) {
        let bots: Vec<_> = self
            .access
            .lock()
            .ok()
            .and_then(|_lock| self.load().ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|row| row.shared_id.as_deref() == Some(id))
            .map(|row| row.bot)
            .collect();
        for bot in bots {
            self.notify_changed(&bot);
        }
    }

    fn load(&self) -> Result<Vec<Connection>, Refused> {
        let file = match fs::File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err(STORE),
        };
        let mut bytes = Vec::new();
        file.take(MAX_STORE + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| STORE)?;
        if bytes.len() as u64 > MAX_STORE {
            return Err(STORE);
        }
        serde_json::from_slice(&bytes).map_err(|_| STORE)
    }

    fn save(&self, rows: &[Connection]) -> Result<(), Refused> {
        let bytes = serde_json::to_vec(rows).map_err(|_| STORE)?;
        crate::private_file::write(&self.path, &bytes).map_err(|_| STORE)?;
        self.replace_direct_cache(rows);
        Ok(())
    }

    pub fn on_changed(&self, callback: ConnectionsChanged) {
        let _ = self.changed.set(callback);
    }

    pub fn notify_changed(&self, bot: &str) {
        if let Some(changed) = self.changed.get() {
            changed(bot);
        }
    }

    pub fn warm_direct_cache(&self) -> Result<(), Refused> {
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        self.replace_direct_cache(&self.load()?);
        Ok(())
    }

    fn replace_direct_cache(&self, rows: &[Connection]) {
        let next = rows
            .iter()
            .filter(|row| row.shared_id.is_none() && row.view.local_url.is_some())
            .map(|row| {
                (
                    row.view.id.clone(),
                    DirectCached {
                        secret: Arc::from(row.token.as_str()),
                        version: row.view.signing_version,
                    },
                )
            })
            .collect();
        *self.direct.lock().unwrap_or_else(PoisonError::into_inner) = next;
    }

    /// No disk access or store lock; the final check under access still guards rotation.
    pub fn verify_direct_cached(
        &self,
        id: &str,
        signed: &[u8; 32],
        timestamp: Option<&str>,
        body: &[u8],
    ) -> DirectPrecheck {
        let entry = self
            .direct
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned();
        let Some(entry) = entry else {
            return DirectPrecheck::Unknown;
        };
        if !receiver::verifies(&entry.secret, entry.version, timestamp, body, signed) {
            return DirectPrecheck::BadSignature;
        }
        DirectPrecheck::Ready
    }

    fn get(&self, bot: &str, incarnation: &str, id: &str) -> Result<Connection, Refused> {
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        let rows = self.load()?;
        rows.iter()
            .find(|row| row.matches_bot(bot, incarnation) && row.view.id == id)
            .map(|row| self.resolve(&rows, row))
            .ok_or(MISSING_CONNECTION)
    }

    pub fn direct_source_exists(&self) -> Result<bool, Refused> {
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        Ok(self
            .load()?
            .iter()
            .any(|row| row.shared_id.is_none() && row.view.local_url.is_some()))
    }

    pub fn is_direct(&self, bot: &str, incarnation: &str, id: &str) -> Result<bool, Refused> {
        Ok(self.get(bot, incarnation, id)?.view.local_url.is_some())
    }

    pub fn with_direct_source(
        &self,
        id: &str,
        signed: &[u8; 32],
        timestamp: Option<&str>,
        body: &[u8],
        dispatch: impl FnOnce(&[DirectRecipient], Option<&str>) -> StatusCode,
    ) -> StatusCode {
        // Serialize with disable/rotate/remove until the acceptance transaction has committed.
        let Ok(_lock) = self.access.lock() else {
            return StatusCode::SERVICE_UNAVAILABLE;
        };
        let Ok(rows) = self.load() else {
            return StatusCode::SERVICE_UNAVAILABLE;
        };
        let Some(source) = rows.iter().find(|row| {
            row.shared_id.is_none() && row.view.id == id && row.view.local_url.is_some()
        }) else {
            return StatusCode::NOT_FOUND;
        };
        if !receiver::verifies(
            &source.token,
            source.view.signing_version,
            timestamp,
            body,
            signed,
        ) {
            return StatusCode::UNAUTHORIZED;
        }
        let recipients: Vec<DirectRecipient> = rows
            .iter()
            .filter(|row| {
                (row.shared_id.is_none() && row.view.id == id)
                    || row.shared_id.as_deref() == Some(id)
            })
            .map(|row| {
                let resolved = self.resolve(&rows, row);
                DirectRecipient {
                    connection_id: row.view.id.clone(),
                    bot: row.bot.clone(),
                    owner: row.incarnation.clone(),
                    kind: resolved.view.kind,
                    repo: resolved.view.repo.clone(),
                    active: resolved.view.enabled && resolved.view.tested,
                    grant_repository: row.github_grant.as_ref().map(|grant| grant.repository),
                }
            })
            .collect();
        dispatch(
            &recipients,
            timestamp.filter(|_| source.view.signing_version == Some(receiver::TIMESTAMPED)),
        )
    }

    pub fn trigger_sources(
        &self,
        bot: &str,
        owner: Option<&str>,
    ) -> Result<Vec<TriggerSource>, Refused> {
        let Some(owner) = owner else {
            return Ok(vec![]);
        };
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        let rows = self.load()?;
        Ok(rows
            .iter()
            .filter(|row| row.matches_bot(bot, owner) && row.view.kind != ConnectionKind::Github)
            .map(|row| self.resolve(&rows, row))
            .map(|row| TriggerSource {
                id: row.view.id,
                label: if !row.view.repo.is_empty() {
                    row.view.repo
                } else if row.view.local_url.is_some() {
                    "Direct webhook".to_owned()
                } else {
                    "Signed webhook".to_owned()
                },
                kind: row.view.kind,
                active: row.view.enabled && row.view.tested,
            })
            .collect())
    }

    pub fn create_local(
        &self,
        bot: &str,
        incarnation: &str,
        spec: NewLocalWebhook<'_>,
        port: u16,
    ) -> Result<(String, String), Refused> {
        let NewLocalWebhook {
            kind,
            repo,
            github_grant,
            public_origin,
        } = spec;
        let public = validated_public_origin(public_origin)?;
        let repo = match kind {
            ConnectionKind::Generic => String::new(),
            ConnectionKind::Github | ConnectionKind::GithubEvents => repo_name(repo)?,
        };
        let id = uuid::Uuid::new_v4().simple().to_string();
        let url = local_url(port, &id);
        let secret = receiver::signing_secret()?;
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        let mut rows = self.load()?;
        rows.retain(|row| row.bot != bot || row.incarnation == incarnation);
        if rows.len() >= MAX_CONNECTIONS {
            return Err(Refused(
                "Remove an existing connection before adding another.",
            ));
        }
        rows.push(Connection {
            bot: bot.into(),
            incarnation: incarnation.into(),
            token: secret.clone(),
            generation: 0,
            shared_id: None,
            github_grant,
            view: ConnectionView {
                url: public.map_or_else(|| url.clone(), |origin| format!("{origin}/hooks/{id}")),
                local_url: Some(url),
                id: id.clone(),
                relay: String::new(),
                kind,
                signing_version: kind.signing_version(),
                repo,
                enabled: false,
                tested: false,
                recent: Vec::new(),
                shared: None,
                needs_repository_access: None,
                needs_reconfiguration: None,
            },
        });
        self.save(&rows)?;
        Ok((id, secret))
    }

    fn probe(&self, row: &Connection, port: u16) -> Result<(), Refused> {
        const BLOCKED: Refused =
            Refused("The local webhook test did not reach this bot's receiver.");
        let body = b"{}";
        let timestamp =
            (row.view.signing_version == Some(receiver::TIMESTAMPED)).then(receiver::timestamp_now);
        let mut request = self
            .loopback
            .post(local_url(port, &row.view.id))
            .header("content-type", "application/json")
            .header("x-lynx-test", "1")
            .header(
                "x-hub-signature-256",
                receiver::signature(&row.token, timestamp.as_deref(), body),
            );
        if let Some(timestamp) = timestamp {
            request = request.header(receiver::TIMESTAMP, timestamp);
        }
        let response = request.send(body.as_slice()).map_err(|_| BLOCKED)?;
        if response.status() != StatusCode::NO_CONTENT {
            return Err(BLOCKED);
        }
        Ok(())
    }

    #[cfg(test)]
    fn mutate(
        &self,
        bot: &str,
        incarnation: &str,
        action: ConnectionAction,
    ) -> Result<ConnectionUpdate, Refused> {
        self.mutate_with_receiver(bot, incarnation, action, None)
    }

    pub fn mutate_with_receiver(
        &self,
        bot: &str,
        incarnation: &str,
        action: ConnectionAction,
        port: Option<u16>,
    ) -> Result<ConnectionUpdate, Refused> {
        let mut signing_secret = None;
        match action {
            ConnectionAction::List => {}
            ConnectionAction::Create {
                kind,
                repo,
                repository_id,
                public_origin,
            } => {
                let port = port.ok_or(Refused("The bot receiver isn't running."))?;
                let (grant, repo) = match kind {
                    ConnectionKind::GithubEvents if self.typed_repository => (None, repo),
                    ConnectionKind::GithubEvents => {
                        let grant = self.webhook_grant(incarnation, &repository_id)?;
                        let repo = grant.name.clone();
                        (Some(grant), repo)
                    }
                    ConnectionKind::Generic => (None, String::new()),
                    ConnectionKind::Github => (None, repo),
                };
                signing_secret = Some(
                    self.create_local(
                        bot,
                        incarnation,
                        NewLocalWebhook {
                            kind,
                            repo: &repo,
                            github_grant: grant,
                            public_origin: &public_origin,
                        },
                        port,
                    )?
                    .1,
                );
            }
            ConnectionAction::ReusableGitHubEvents { repository_id } => {
                let grant = self.webhook_grant(incarnation, &repository_id)?;
                let _lock = self.access.lock().map_err(|_| BUSY)?;
                let rows = self.load()?;
                return Ok(ConnectionUpdate {
                    connections: self
                        .reusable(&rows, incarnation, &grant)
                        .map(|row| row.view.clone())
                        .collect(),
                    signing_secret: None,
                });
            }
            ConnectionAction::AttachGitHubEvents {
                source_id,
                repository_id,
            } => {
                let grant = self.webhook_grant(incarnation, &repository_id)?;
                let _lock = self.access.lock().map_err(|_| BUSY)?;
                let mut rows = self.load()?;
                let source = self
                    .reusable(&rows, incarnation, &grant)
                    .find(|row| row.view.id == source_id)
                    .ok_or(MISSING_CONNECTION)?
                    .view
                    .clone();
                if rows.len() >= MAX_CONNECTIONS {
                    return Err(Refused(
                        "Remove an existing connection before adding another.",
                    ));
                }
                let mut view = source;
                view.id = uuid::Uuid::new_v4().simple().to_string();
                view.shared = Some(true);
                rows.push(Connection {
                    bot: bot.to_owned(),
                    incarnation: incarnation.to_owned(),
                    token: String::new(),
                    generation: 0,
                    shared_id: Some(source_id),
                    github_grant: Some(grant),
                    view,
                });
                self.save(&rows)?;
            }
            ConnectionAction::Refresh { id } => {
                // Local deliveries are already in this process; refreshing only re-reads
                // the stored rows and their recent receipts. It never contacts a sender.
                self.get(bot, incarnation, &id)?;
            }
            action => {
                let id = match &action {
                    ConnectionAction::Test { id }
                    | ConnectionAction::SetEnabled { id, .. }
                    | ConnectionAction::Rotate { id }
                    | ConnectionAction::Remove { id } => id.clone(),
                    _ => return Err(FORMAT),
                };
                let probe = if matches!(action, ConnectionAction::Test { .. }) {
                    let snapshot = self.get(bot, incarnation, &id)?;
                    if snapshot.shared_id.is_none() && snapshot.view.local_url.is_some() {
                        self.probe(
                            &snapshot,
                            port.ok_or(Refused("The bot receiver isn't running."))?,
                        )?;
                        Some(snapshot.generation)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let _lock = self.access.lock().map_err(|_| BUSY)?;
                let mut rows = self.load()?;
                let Some(index) = rows
                    .iter()
                    .position(|row| row.matches_bot(bot, incarnation) && row.view.id == id)
                else {
                    return Err(Refused("Connection not found."));
                };
                if rows[index].shared_id.is_some() {
                    if !matches!(action, ConnectionAction::Remove { .. }) {
                        return Err(Refused(
                            "Manage this shared webhook from its original connection.",
                        ));
                    }
                    rows.remove(index);
                    self.save(&rows)?;
                    let connections = self.views(rows, bot, incarnation, port);
                    drop(_lock);
                    return Ok(ConnectionUpdate {
                        connections,
                        signing_secret,
                    });
                }
                if rows[index].view.local_url.is_none() {
                    // Relay-era rows are preserved locally but inert: removal is the only
                    // operation, and it happens without contacting the former relay.
                    if !matches!(action, ConnectionAction::Remove { .. }) {
                        return Err(LEGACY_RECONFIGURE);
                    }
                    rows.remove(index);
                    self.save(&rows)?;
                    let connections = self.views(rows, bot, incarnation, port);
                    drop(_lock);
                    return Ok(ConnectionUpdate {
                        connections,
                        signing_secret,
                    });
                }
                if matches!(action, ConnectionAction::SetEnabled { enabled: true, .. })
                    && self
                        .resolve(&rows, &rows[index])
                        .view
                        .needs_repository_access
                        == Some(true)
                {
                    return Err(Refused(
                        "Connect the repository before enabling this webhook.",
                    ));
                }
                let row = &mut rows[index];
                row.generation = row.generation.wrapping_add(1);
                match action {
                    ConnectionAction::Remove { .. } => {
                        rows.remove(index);
                    }
                    ConnectionAction::Rotate { .. } => {
                        let secret = receiver::signing_secret()?;
                        row.token.clone_from(&secret);
                        row.view.signing_version = row.view.kind.signing_version();
                        row.view.enabled = false;
                        row.view.tested = false;
                        signing_secret = Some(secret);
                    }
                    ConnectionAction::SetEnabled { enabled, .. } => {
                        if enabled && (!row.view.tested || port.is_none()) {
                            return Err(Refused("Test the local webhook before enabling it."));
                        }
                        row.view.enabled = enabled;
                    }
                    ConnectionAction::Test { .. } => {
                        if probe != Some(row.generation.wrapping_sub(1)) {
                            return Err(Refused("The webhook changed during its test. Try again."));
                        }
                        row.view.tested = true;
                    }
                    _ => return Err(FORMAT),
                }
                self.save(&rows)?;
                let connections = self.views(rows, bot, incarnation, port);
                drop(_lock);
                self.notify_shared(&id);
                return Ok(ConnectionUpdate {
                    connections,
                    signing_secret,
                });
            }
        }
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        Ok(ConnectionUpdate {
            connections: self.views(self.load()?, bot, incarnation, port),
            signing_secret,
        })
    }
}

fn local_url(port: u16, id: &str) -> String {
    format!("http://127.0.0.1:{port}/hooks/{id}")
}

fn views(rows: Vec<Connection>, bot: &str, owner: &str, port: Option<u16>) -> Vec<ConnectionView> {
    rows.into_iter()
        .filter(|row| row.matches_bot(bot, owner))
        .map(|row| {
            let shared_id = row.shared_id.clone();
            let mut view = row.view;
            if let (Some(port), Some(stored)) = (port, &view.local_url) {
                // A shared alias keeps its own row id, but the route is the source hook.
                let hook = shared_id.as_deref().unwrap_or(&view.id);
                let actual = local_url(port, hook);
                if view.url == *stored {
                    view.url.clone_from(&actual);
                }
                view.local_url = Some(actual);
            }
            view
        })
        .collect()
}

impl Connection {
    fn matches_bot(&self, bot: &str, incarnation: &str) -> bool {
        !incarnation.is_empty() && self.bot == bot && self.incarnation == incarnation
    }
}

/// A non-secret ownership marker, deleted with the bot directory. The connection credential stays
/// outside this directory; merely knowing the marker does not authorize a remote request.
pub fn read_incarnation(folder: &Path) -> Result<Option<String>, Refused> {
    if !fs::symlink_metadata(folder).map_err(|_| STORE)?.is_dir() {
        return Err(STORE);
    }
    let marker = folder.join(INCARNATION_FILE);
    match fs::symlink_metadata(&marker) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Ok(meta) if meta.is_file() && meta.len() == INCARNATION_LEN as u64 => {}
        _ => return Err(STORE),
    }
    let mut value = String::new();
    fs::File::open(marker)
        .map_err(|_| STORE)?
        .take((INCARNATION_LEN + 1) as u64)
        .read_to_string(&mut value)
        .map_err(|_| STORE)?;
    if !valid_hex(&value, INCARNATION_LEN) {
        return Err(STORE);
    }
    Ok(Some(value))
}

pub fn create_incarnation(folder: &Path) -> Result<String, Refused> {
    if let Some(incarnation) = read_incarnation(folder)? {
        return Ok(incarnation);
    }
    let value = uuid::Uuid::new_v4().simple().to_string();
    let mut staging = tempfile::NamedTempFile::new_in(folder).map_err(|_| STORE)?;
    staging.write_all(value.as_bytes()).map_err(|_| STORE)?;
    staging.as_file().sync_all().map_err(|_| STORE)?;
    match staging.persist_noclobber(folder.join(INCARNATION_FILE)) {
        Ok(_) => Ok(value),
        Err(error) if error.error.kind() == ErrorKind::AlreadyExists => {
            read_incarnation(folder)?.ok_or(STORE)
        }
        Err(_) => Err(STORE),
    }
}

const BUSY: Refused = Refused("Could not lock bot connections.");
const STORE: Refused = Refused("Could not read or save bot connections.");
const FORMAT: Refused = Refused("Invalid webhook connection data.");

fn valid_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validated_public_origin(value: &str) -> Result<Option<String>, Refused> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let refused = || Refused("Enter an HTTPS public origin, without a path.");
    let url = Url::parse(value).map_err(|_| refused())?;
    if url.scheme() != "https"
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(refused());
    }
    Ok(Some(url.origin().ascii_serialization()))
}

fn repo_name(value: &str) -> Result<String, Refused> {
    let Some((owner, repo)) = value.trim().split_once('/') else {
        return Err(Refused("Enter the GitHub repository as owner/repository."));
    };
    if owner.is_empty()
        || owner.len() > 39
        || !owner
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        || repo.is_empty()
        || repo.len() > 100
        || matches!(repo, "." | "..")
        || !repo
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(Refused("Enter the GitHub repository as owner/repository."));
    }
    Ok(format!("{owner}/{repo}").to_ascii_lowercase())
}

/// What the person asks of a bot's connections, with the receiver started when it needs one.
pub fn manage(
    service: &BotConnections,
    triggers: &Arc<BotTriggers>,
    bots_dir: &Path,
    bot_id: &str,
    request: ConnectionAction,
) -> Result<ConnectionUpdate, Refused> {
    // Nothing outside the app wakes the bot that acts on it.
    if super::lynx_bot::is_lynx(bot_id)
        && matches!(
            request,
            ConnectionAction::Create { .. } | ConnectionAction::AttachGitHubEvents { .. }
        )
    {
        return Err(Refused("The Lynx bot has no triggers."));
    }
    let folder = BotFolder::existing(bots_dir, bot_id)?;
    let marker = if matches!(
        request,
        ConnectionAction::Create { .. } | ConnectionAction::AttachGitHubEvents { .. }
    ) {
        create_incarnation(folder.dir())?
    } else {
        read_incarnation(folder.dir())?.unwrap_or_default()
    };
    let start = match &request {
        ConnectionAction::Create { .. } => true,
        ConnectionAction::Test { id } | ConnectionAction::SetEnabled { id, enabled: true } => {
            service.is_direct(bot_id, &marker, id).unwrap_or(false)
        }
        _ => false,
    };
    let port = if start {
        Some(triggers.ensure_desktop_receiver()?)
    } else {
        triggers.direct_port()
    };
    let changed = !matches!(
        request,
        ConnectionAction::List
            | ConnectionAction::Refresh { .. }
            | ConnectionAction::ReusableGitHubEvents { .. }
    );
    let mut update = service.mutate_with_receiver(bot_id, &marker, request, port)?;
    if changed {
        service.notify_changed(bot_id);
    }
    for view in update
        .connections
        .iter_mut()
        .filter(|view| view.local_url.is_some())
    {
        // Receipts are keyed by the source hook id in the local URL (shared aliases
        // keep the source route while carrying their own row id).
        let hook = view
            .local_url
            .as_deref()
            .unwrap_or_default()
            .rsplit('/')
            .next()
            .unwrap_or_default();
        if let Ok(recent) = triggers.direct_recent(hook) {
            view.recent = recent;
        }
    }
    Ok(update)
}

#[cfg(test)]
mod tests {
    use super::*;
    const TEST_MARKER: &str = "11111111111111111111111111111111";

    #[test]
    fn public_origins_are_https_origins_without_credentials_or_paths() {
        assert_eq!(validated_public_origin("").unwrap(), None);
        assert_eq!(
            validated_public_origin("https://hooks.example.com").unwrap(),
            Some("https://hooks.example.com".into())
        );
        for address in [
            "http://hooks.example.com",
            "http://127.0.0.1:47180",
            "https://user@hooks.example.com",
            "https://hooks.example.com/path",
            "https://hooks.example.com?q=x",
            "file://localhost/etc",
            "https://hooks.example.com/#hidden",
        ] {
            assert!(validated_public_origin(address).is_err(), "{address}");
        }
    }

    #[test]
    fn repository_scope_is_a_single_canonical_name() {
        assert_eq!(repo_name(" Owner/Repo ").unwrap(), "owner/repo");
        for name in ["repo", "owner/..", "../repo", "owner/x/y", "owner/*"] {
            assert!(repo_name(name).is_err(), "{name}");
        }
    }

    #[test]
    fn missing_store_is_empty_and_never_overwrites_corrupt_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let service = BotConnections::new(path.clone());
        assert!(
            service
                .mutate("ada", TEST_MARKER, ConnectionAction::List)
                .unwrap()
                .connections
                .is_empty()
        );
        fs::write(&path, "not-json").unwrap();
        assert!(
            service
                .mutate("ada", TEST_MARKER, ConnectionAction::List)
                .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "not-json");
    }

    fn legacy_row() -> Connection {
        Connection {
            bot: "ada".into(),
            incarnation: TEST_MARKER.into(),
            token: "a".repeat(64),
            generation: 0,
            shared_id: None,
            github_grant: None,
            view: ConnectionView {
                id: "old-hook".into(),
                local_url: None,
                relay: "https://relay.example.com".into(),
                url: "https://relay.example.com/hooks/old".into(),
                kind: ConnectionKind::Generic,
                signing_version: None,
                repo: String::new(),
                enabled: true,
                tested: true,
                recent: Vec::new(),
                shared: None,
                needs_repository_access: None,
                needs_reconfiguration: None,
            },
        }
    }

    #[test]
    fn legacy_relay_connection_is_preserved_inert_and_removable_locally() {
        let temp = tempfile::tempdir().unwrap();
        let service = BotConnections::new(temp.path().join("connections.json"));
        service.save(&[legacy_row()]).unwrap();
        let listed = service
            .mutate("ada", TEST_MARKER, ConnectionAction::List)
            .unwrap();
        assert_eq!(listed.connections.len(), 1, "legacy row is not deleted");
        assert!(
            !listed.connections[0].enabled,
            "legacy routes never activate"
        );
        assert_eq!(listed.connections[0].needs_reconfiguration, Some(true));
        assert!(listed.connections[0].local_url.is_none());
        for action in [
            ConnectionAction::Test {
                id: "old-hook".into(),
            },
            ConnectionAction::SetEnabled {
                id: "old-hook".into(),
                enabled: true,
            },
            ConnectionAction::Rotate {
                id: "old-hook".into(),
            },
        ] {
            let error = match service.mutate("ada", TEST_MARKER, action) {
                Ok(_) => panic!("legacy actions must be refused"),
                Err(error) => error,
            };
            assert!(error.to_string().contains("former relay"), "{error}");
        }
        // Refresh is a local re-read only; it neither contacts the relay nor enables.
        let refreshed = service
            .mutate(
                "ada",
                TEST_MARKER,
                ConnectionAction::Refresh {
                    id: "old-hook".into(),
                },
            )
            .unwrap();
        assert!(!refreshed.connections[0].enabled);
        let removed = service
            .mutate(
                "ada",
                TEST_MARKER,
                ConnectionAction::Remove {
                    id: "old-hook".into(),
                },
            )
            .unwrap();
        assert!(removed.connections.is_empty());
        assert!(service.load().unwrap().is_empty());
    }

    #[test]
    fn recreated_bot_cannot_pull_or_control_the_previous_incarnations_connection() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("ada");
        fs::create_dir(&directory).unwrap();
        let old = create_incarnation(&directory).unwrap();
        assert_eq!(
            read_incarnation(&directory).unwrap().as_deref(),
            Some(old.as_str())
        );
        assert_eq!(
            create_incarnation(&directory).unwrap(),
            old,
            "reload uses same marker"
        );
        let service = BotConnections::new(temp.path().join("private-connections.json"));
        let mut retired = legacy_row();
        retired.incarnation = old.clone();
        service.save(&[retired]).unwrap();
        assert_eq!(
            service
                .mutate("ada", &old, ConnectionAction::List)
                .unwrap()
                .connections
                .len(),
            1
        );

        fs::remove_dir_all(&directory).unwrap();
        fs::create_dir(&directory).unwrap();
        assert_eq!(read_incarnation(&directory).unwrap(), None);
        let new = create_incarnation(&directory).unwrap();
        assert_ne!(old, new);
        assert!(
            service
                .mutate("ada", &new, ConnectionAction::List)
                .unwrap()
                .connections
                .is_empty()
        );
        assert!(
            service
                .mutate(
                    "ada",
                    &new,
                    ConnectionAction::Remove {
                        id: "old-hook".into()
                    }
                )
                .is_err()
        );
        assert_eq!(
            service.load().unwrap().len(),
            1,
            "control did not alter old connection metadata"
        );
    }

    #[test]
    fn local_creation_covers_github_and_generic_without_an_admin_key() {
        let temp = tempfile::tempdir().unwrap();
        let service = BotConnections::new(temp.path().join("connections.json"));
        let port = Some(47180);
        let github = service
            .mutate_with_receiver(
                "ada",
                TEST_MARKER,
                ConnectionAction::Create {
                    kind: ConnectionKind::Github,
                    repo: "Lynx/Example".into(),
                    repository_id: String::new(),
                    public_origin: String::new(),
                },
                port,
            )
            .unwrap();
        let view = &github.connections[0];
        assert_eq!(view.kind, ConnectionKind::Github);
        assert_eq!(view.repo, "lynx/example");
        assert_eq!(view.signing_version, None, "GitHub signs the raw body only");
        assert!(
            !view.enabled && !view.tested,
            "new webhooks start paused and untested"
        );
        let local = view.local_url.clone().unwrap();
        assert_eq!(local, format!("http://127.0.0.1:47180/hooks/{}", view.id));
        assert_eq!(view.url, local);
        assert_eq!(github.signing_secret.as_deref().unwrap().len(), 64);
        assert!(
            service
                .mutate_with_receiver(
                    "ada",
                    TEST_MARKER,
                    ConnectionAction::SetEnabled {
                        id: view.id.clone(),
                        enabled: true,
                    },
                    port,
                )
                .is_err(),
            "enabling requires the local test first"
        );

        let generic = service
            .mutate_with_receiver(
                "ada",
                TEST_MARKER,
                ConnectionAction::Create {
                    kind: ConnectionKind::Generic,
                    repo: String::new(),
                    repository_id: String::new(),
                    public_origin: "https://hooks.example.test".into(),
                },
                port,
            )
            .unwrap();
        let view = &generic.connections[1];
        assert_eq!(view.signing_version, Some(receiver::TIMESTAMPED));
        assert_eq!(
            view.url,
            format!("https://hooks.example.test/hooks/{}", view.id)
        );
        assert!(
            view.local_url
                .as_deref()
                .unwrap()
                .starts_with("http://127.0.0.1:47180/hooks/")
        );

        // GitHub event webhooks still require a repository granted to this bot.
        assert!(
            service
                .mutate_with_receiver(
                    "ada",
                    TEST_MARKER,
                    ConnectionAction::Create {
                        kind: ConnectionKind::GithubEvents,
                        repo: String::new(),
                        repository_id: "5:42".into(),
                        public_origin: String::new(),
                    },
                    port,
                )
                .is_err()
        );
    }
}
