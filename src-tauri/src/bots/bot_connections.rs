//! Inbound connector rules owned by the person. Direct HTTP is separate from relay control.
//! External payloads never become bot instructions or commands: the first action is a receipt in
//! the bot's inbox. No tokens are passed to an agent or included in the bot's home.
use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use hyper::StatusCode;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use specta::Type;
use tauri::{State, WebviewWindow};
use url::Url;

use super::bot_catalog::{BotCatalog, GitEventGrant};
use super::bot_folder::{BotFolder, BotsRoot};
use super::bot_triggers::{BotTriggers, TriggerEvent, TriggerSource};
use super::trigger_webhook_payload::WebhookPayloadConfig;
use super::trigger_webhook_receiver as receiver;
use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;

const MAX_CONNECTIONS: usize = 24;
const MAX_RECENT: usize = 50;
const MAX_STORE: u64 = 512 * 1024;
const RESPONSE_LIMIT: u64 = 128 * 1024;
const INCARNATION_FILE: &str = ".connections-owner";
const INCARNATION_LEN: usize = 32;
const MISSING_CONNECTION: AppError = AppError::ChangeRefused("Connection not found.");
const MISSING_RELAY_HOOK: AppError =
    AppError::ChangeRefused("The connection does not exist on this relay.");
const PROJECTION_RELAY: AppError =
    AppError::ChangeRefused("Update the webhook relay to use payload fields, then try again.");

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionKind {
    Generic,
    Github,
    GithubEvents,
}

impl ConnectionKind {
    fn relay_kind(self) -> &'static str {
        match self {
            Self::Generic => "generic",
            Self::Github => "github",
            Self::GithubEvents => "github_events",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Feed {
    pub events: Vec<TriggerEvent>,
    pub replay_floor: i64,
    pub latest_id: i64,
}

impl Feed {
    pub(super) fn latest(&self) -> i64 {
        self.latest_id
    }
}

#[derive(Clone, Copy)]
pub(super) struct ProjectionKey<'a> {
    pub rule: &'a str,
    pub revision: &'a str,
}

impl ProjectionKey<'_> {
    fn valid(self) -> bool {
        valid_hex(self.rule, 32) && valid_hex(self.revision, 32)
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
    pub relay: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_url: Option<String>,
    pub kind: ConnectionKind,
    // Older profiles and relay versions omit this field (body-only signing).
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Created {
    id: String,
    control_token: String,
    signing_secret: String,
    signing_version: Option<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rotated {
    signing_secret: String,
    signing_version: Option<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Readback {
    signing_version: Option<u8>,
    enabled: bool,
    tested: bool,
    deliveries: Vec<WireDelivery>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireDelivery {
    id: u32,
    at: u32,
    kind: DeliveryKind,
    run_id: Option<u64>,
}

#[derive(Deserialize, Type)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ConnectionAction {
    List,
    Create {
        relay: String,
        token: String,
        kind: ConnectionKind,
        repo: String,
    },
    CreateGitHubEvents {
        relay: String,
        token: String,
        repository_id: String,
    },
    ReusableGitHubEvents {
        repository_id: String,
    },
    AttachGitHubEvents {
        source_id: String,
        repository_id: String,
    },
    CreateDirect {
        public_origin: String,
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

#[derive(Serialize, Type)]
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

type ConnectionsChanged = Arc<dyn Fn(&str) + Send + Sync>;

/// Outcome of checking a direct webhook signature against the in-memory cache, before any
/// admission slot or the store lock is taken.
pub(super) enum DirectPrecheck {
    Unknown,
    BadSignature,
    Ready,
}

pub struct BotConnections {
    path: PathBuf,
    access: Mutex<()>,
    // Loaded before listening, then replaced only after a successful save under access.
    direct: Mutex<HashMap<String, DirectCached>>,
    changed: OnceLock<ConnectionsChanged>,
    catalog: OnceLock<Arc<BotCatalog>>,
    agent: ureq::Agent,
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
            loopback: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(5)))
                .proxy(None)
                .max_redirects(0)
                .http_status_as_error(false)
                .build()
                .new_agent(),
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(5)))
                .max_redirects(0)
                .http_status_as_error(false)
                .build()
                .new_agent(),
        }
    }

    pub fn start(self: &Arc<Self>, bots: Arc<BotsRoot>) {
        let service = Arc::clone(self);
        let started = std::thread::Builder::new()
            .name("lynx-bot-relay".into())
            .spawn(move || {
                // No connection means no HTTP work. Round-robin across enabled rules so a slow
                // host doesn't hold up UI operations or create concurrent requests.
                let mut cursor = 0usize;
                loop {
                    std::thread::sleep(Duration::from_secs(5));
                    let active = service.active();
                    if let Ok(active) = active
                        && !active.is_empty()
                    {
                        let selected = &active[cursor % active.len()];
                        cursor = cursor.wrapping_add(1);
                        if let Ok(folder) = BotFolder::existing(&bots.0, &selected.bot)
                            && read_incarnation(folder.dir()).ok().flatten().as_deref()
                                == Some(selected.incarnation.as_str())
                        {
                            let _ = service.refresh(selected);
                        }
                    }
                }
            });
        if started.is_err() {
            log::warn!("could not start bot connector polling");
        }
    }

    pub(crate) fn set_catalog(&self, catalog: Arc<BotCatalog>) {
        let _ = self.catalog.set(catalog);
    }

    pub(super) fn catalog_changed(&self) {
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

    fn webhook_grant(&self, owner: &str, selector: &str) -> Result<GitEventGrant, AppError> {
        self.catalog
            .get()
            .and_then(|catalog| catalog.webhook_grant(owner, selector).ok())
            .ok_or(AppError::ChangeRefused(
                "Grant this bot access to that repository first.",
            ))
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
                current.view.relay.clone_from(&source.view.relay);
                current.view.url.clone_from(&source.view.url);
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

    fn active(&self) -> Result<Vec<Connection>, AppError> {
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        Ok(self
            .load()?
            .into_iter()
            .filter(|row| {
                row.view.enabled && row.view.local_url.is_none() && row.shared_id.is_none()
            })
            .collect())
    }

    fn load(&self) -> Result<Vec<Connection>, AppError> {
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

    fn save(&self, rows: &[Connection]) -> Result<(), AppError> {
        let bytes = serde_json::to_vec(rows).map_err(|_| STORE)?;
        crate::private_file::write(&self.path, &bytes).map_err(|_| STORE)?;
        self.replace_direct_cache(rows);
        Ok(())
    }

    pub(crate) fn on_changed(&self, callback: ConnectionsChanged) {
        let _ = self.changed.set(callback);
    }

    pub(super) fn notify_changed(&self, bot: &str) {
        if let Some(changed) = self.changed.get() {
            changed(bot);
        }
    }

    pub(super) fn warm_direct_cache(&self) -> Result<(), AppError> {
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        self.replace_direct_cache(&self.load()?);
        Ok(())
    }

    fn replace_direct_cache(&self, rows: &[Connection]) {
        let next = rows
            .iter()
            .filter(|row| row.view.local_url.is_some() && row.view.kind == ConnectionKind::Generic)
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
    pub(super) fn verify_direct_cached(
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

    fn call<T: DeserializeOwned>(
        &self,
        url: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<T, AppError> {
        let auth = format!("Bearer {token}");
        let mut response = match body {
            Some(body) => self
                .agent
                .post(url)
                .header("authorization", &auth)
                .header("content-type", "application/json")
                .send(body.to_string()),
            None => self.agent.get(url).header("authorization", &auth).call(),
        }
        .map_err(|_| AppError::ChangeRefused("Relay unavailable. Check its address and TLS."))?;
        match response.status().as_u16() {
            200..=299 => {}
            401 | 403 => {
                return Err(AppError::ChangeRefused(
                    "Relay rejected the supplied credential.",
                ));
            }
            404 => return Err(MISSING_RELAY_HOOK),
            409 => {
                return Err(AppError::ChangeRefused(
                    "The relay cannot apply this change. Test the connection first and check its limits.",
                ));
            }
            _ => {
                return Err(AppError::ChangeRefused(
                    "The relay returned an unexpected response.",
                ));
            }
        }
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(RESPONSE_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| FORMAT)?;
        if bytes.len() as u64 > RESPONSE_LIMIT {
            return Err(FORMAT);
        }
        serde_json::from_slice(&bytes).map_err(|_| FORMAT)
    }

    fn get(&self, bot: &str, incarnation: &str, id: &str) -> Result<Connection, AppError> {
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        let rows = self.load()?;
        rows.iter()
            .find(|row| row.matches_bot(bot, incarnation) && row.view.id == id)
            .map(|row| self.resolve(&rows, row))
            .ok_or(MISSING_CONNECTION)
    }

    pub(super) fn direct_source_exists(&self) -> Result<bool, AppError> {
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        Ok(self.load()?.iter().any(|row| row.view.local_url.is_some()))
    }

    pub(super) fn is_direct(
        &self,
        bot: &str,
        incarnation: &str,
        id: &str,
    ) -> Result<bool, AppError> {
        Ok(self.get(bot, incarnation, id)?.view.local_url.is_some())
    }

    pub(super) fn with_direct_source(
        &self,
        id: &str,
        signed: &[u8; 32],
        timestamp: Option<&str>,
        body: &[u8],
        dispatch: impl FnOnce(&str, &str, bool, Option<&str>) -> StatusCode,
    ) -> StatusCode {
        // Serialize with disable/rotate/remove until the acceptance transaction has committed.
        let Ok(_lock) = self.access.lock() else {
            return StatusCode::SERVICE_UNAVAILABLE;
        };
        let Ok(rows) = self.load() else {
            return StatusCode::SERVICE_UNAVAILABLE;
        };
        let Some(row) = rows.iter().find(|row| {
            row.view.id == id
                && row.view.local_url.is_some()
                && row.view.kind == ConnectionKind::Generic
        }) else {
            return StatusCode::NOT_FOUND;
        };
        if !receiver::verifies(
            &row.token,
            row.view.signing_version,
            timestamp,
            body,
            signed,
        ) {
            return StatusCode::UNAUTHORIZED;
        }
        dispatch(
            &row.bot,
            &row.incarnation,
            row.view.enabled && row.view.tested,
            timestamp.filter(|_| row.view.signing_version == Some(receiver::TIMESTAMPED)),
        )
    }

    pub(super) fn trigger_sources(
        &self,
        bot: &str,
        owner: Option<&str>,
    ) -> Result<Vec<TriggerSource>, AppError> {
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
                label: if row.view.local_url.is_some() {
                    "Direct webhook".to_owned()
                } else if row.view.repo.is_empty() {
                    "Signed webhook".to_owned()
                } else {
                    row.view.repo
                },
                kind: row.view.kind,
                active: row.view.enabled && row.view.tested,
            })
            .collect())
    }

    pub(super) fn trigger_feed(
        &self,
        bot: &str,
        owner: &str,
        id: &str,
        after: i64,
    ) -> Result<Feed, AppError> {
        self.trigger_feed_for(bot, owner, id, after, None)
    }

    pub(super) fn trigger_feed_for(
        &self,
        bot: &str,
        owner: &str,
        id: &str,
        after: i64,
        projection: Option<ProjectionKey<'_>>,
    ) -> Result<Feed, AppError> {
        let unavailable = AppError::ChangeRefused(
            "Enable the signed connection before using it as a trigger source.",
        );
        let row = self.get(bot, owner, id)?;
        if row.view.local_url.is_some()
            || !row.view.enabled
            || !row.view.tested
            || row.view.kind == ConnectionKind::Github
        {
            return Err(unavailable);
        }
        let route = match projection {
            Some(key) if key.valid() && row.view.kind == ConnectionKind::Generic => {
                format!("events/{}/{}?after={after}", key.rule, key.revision)
            }
            Some(_) => return Err(FORMAT),
            None => format!("events?after={after}"),
        };
        let feed: Feed = self.call(&endpoint(&row, &route), &row.token, None)?;
        let current = self.get(bot, owner, id)?;
        if !current.view.enabled
            || !current.view.tested
            || current.token != row.token
            || current.view.kind != row.view.kind
            || current.generation != row.generation
        {
            return Err(unavailable);
        }
        if feed.replay_floor < 0
            || feed.latest_id < feed.replay_floor
            || feed.events.len() > 200
            || feed.events.windows(2).any(|e| e[0].id >= e[1].id)
            || feed
                .events
                .iter()
                .any(|e| e.id <= after.max(feed.replay_floor) || e.id > feed.latest_id)
        {
            return Err(FORMAT);
        }
        for event in &feed.events {
            if !event.event.supports_source(row.view.kind)
                || (projection.is_none() && event.webhook_context.is_some())
                || row
                    .github_grant
                    .as_ref()
                    .is_some_and(|grant| event.repository_id != Some(grant.repository))
                || (row.view.kind == ConnectionKind::GithubEvents
                    && !event
                        .repository
                        .as_deref()
                        .is_some_and(|r| r.eq_ignore_ascii_case(&row.view.repo)))
            {
                return Err(FORMAT);
            }
            event.validate()?;
        }
        Ok(feed)
    }

    pub(super) fn configure_projection(
        &self,
        bot: &str,
        owner: &str,
        id: &str,
        key: ProjectionKey<'_>,
        config: Option<&WebhookPayloadConfig>,
    ) -> Result<i64, AppError> {
        if !key.valid() {
            return Err(FORMAT);
        }
        let row = match self.get(bot, owner, id) {
            Err(AppError::ChangeRefused("Connection not found.")) if config.is_none() => {
                return Ok(0);
            }
            other => other?,
        };
        if row.view.kind != ConnectionKind::Generic {
            return Err(FORMAT);
        }
        if row.view.local_url.is_some() {
            return if config.is_none() { Ok(0) } else { Err(FORMAT) };
        }
        if let Some(config) = config {
            if !row.view.enabled || !row.view.tested {
                return Err(AppError::ChangeRefused(
                    "Enable the signed connection before using it as a trigger source.",
                ));
            }
            config.validate()?;
        }
        let reply: Value = match self.call(
            &endpoint(&row, "projection"),
            &row.token,
            Some(json!({"rule": key.rule, "revision": key.revision, "configuration": config})),
        ) {
            Err(AppError::ChangeRefused("The connection does not exist on this relay.")) => {
                return if config.is_some() {
                    Err(PROJECTION_RELAY)
                } else {
                    Ok(0)
                };
            }
            other => other?,
        };
        reply["latestId"]
            .as_i64()
            .filter(|id| *id >= 0)
            .ok_or(FORMAT)
    }

    fn refresh(&self, selected: &Connection) -> Result<(), AppError> {
        if selected.view.local_url.is_some() {
            return Ok(());
        }
        let readback: Readback = self.call(&endpoint(selected, ""), &selected.token, None)?;
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        let mut rows = self.load()?;
        let Some(row) = rows.iter_mut().find(|row| {
            row.matches_bot(&selected.bot, &selected.incarnation) && row.view.id == selected.view.id
        }) else {
            return Ok(());
        };
        // A pull started before a local control change must not overwrite it.
        if row.generation != selected.generation {
            return Ok(());
        }
        if apply_readback(&mut row.view, readback) {
            row.generation = row.generation.wrapping_add(1);
            self.save(&rows)?;
            drop(_lock);
            self.notify_changed(&selected.bot);
            self.notify_shared(&selected.view.id);
        }
        Ok(())
    }

    fn create(
        &self,
        bot: &str,
        incarnation: &str,
        relay: &str,
        admin: &str,
        target: (ConnectionKind, &str),
        github_grant: Option<GitEventGrant>,
    ) -> Result<String, AppError> {
        let (kind, repo) = target;
        let relay = relay_origin(relay)?;
        if !valid_hex(admin, 64) {
            return Err(AppError::ChangeRefused(
                "Enter the relay's 64-character administrator key.",
            ));
        }
        let repo = match kind {
            ConnectionKind::Generic => String::new(),
            ConnectionKind::Github | ConnectionKind::GithubEvents => repo_name(repo)?,
        };
        // Validate capacity under the lock, call the relay without it (its 5 s timeout must
        // not block other connection operations), then revalidate and commit under the lock.
        {
            let _lock = self.access.lock().map_err(|_| BUSY)?;
            let rows = self.load()?;
            // Do not connect to or reconfigure a retired bot's relay while creating a new owner's
            // rule. Dropping stale same-slug metadata is local only.
            let kept = rows
                .iter()
                .filter(|row| row.bot != bot || row.incarnation == incarnation)
                .count();
            if kept >= MAX_CONNECTIONS {
                return Err(AppError::ChangeRefused(
                    "Remove an existing connection before adding another.",
                ));
            }
        }
        let created: Created = self.call(
            &format!("{relay}/v1/hooks"),
            admin,
            Some(json!({"kind":kind.relay_kind(), "repo":repo})),
        )?;
        if !valid_hex(&created.id, 32)
            || !valid_hex(&created.control_token, 64)
            || !valid_hex(&created.signing_secret, 64)
        {
            return Err(FORMAT);
        }
        let hook_id = created.id.clone();
        let control_token = created.control_token.clone();
        let signing_secret = created.signing_secret;
        let refusal = {
            let _lock = self.access.lock().map_err(|_| BUSY)?;
            let mut rows = self.load()?;
            rows.retain(|row| row.bot != bot || row.incarnation == incarnation);
            if rows.len() >= MAX_CONNECTIONS {
                Some(AppError::ChangeRefused(
                    "Remove an existing connection before adding another.",
                ))
            } else if rows.iter().any(|row| row.view.id == hook_id) {
                Some(FORMAT)
            } else {
                rows.push(Connection {
                    bot: bot.to_owned(),
                    incarnation: incarnation.to_owned(),
                    token: control_token.clone(),
                    generation: 0,
                    shared_id: None,
                    github_grant,
                    view: ConnectionView {
                        url: format!("{relay}/hooks/{hook_id}"),
                        id: hook_id.clone(),
                        local_url: None,
                        relay: relay.clone(),
                        kind,
                        signing_version: checked_signing_version(kind, created.signing_version)?,
                        repo,
                        enabled: false,
                        tested: false,
                        recent: Vec::new(),
                        shared: None,
                        needs_repository_access: None,
                    },
                });
                self.save(&rows)?;
                None
            }
        };
        if let Some(error) = refusal {
            // The relay created a hook Lynx is not keeping; do not leave it orphaned there.
            self.delete_hook(&relay, &hook_id, &control_token);
            return Err(error);
        }
        Ok(signing_secret)
    }

    /// Best-effort removal of a hook at the relay, by its control token. Tries DELETE first,
    /// then the relay's remove action, which current relays implement.
    fn delete_hook(&self, relay: &str, id: &str, control_token: &str) {
        let auth = format!("Bearer {control_token}");
        let removed = self
            .agent
            .delete(format!("{relay}/v1/hooks/{id}"))
            .header("authorization", &auth)
            .call()
            .map(|response| response.status().is_success())
            .unwrap_or(false);
        if !removed {
            let _ = self
                .agent
                .post(format!("{relay}/v1/hooks/{id}/remove"))
                .header("authorization", &auth)
                .header("content-type", "application/json")
                .send("{}");
        }
    }

    pub(super) fn create_direct(
        &self,
        bot: &str,
        incarnation: &str,
        public_origin: &str,
        port: u16,
    ) -> Result<(String, String), AppError> {
        let public = if public_origin.trim().is_empty() {
            None
        } else {
            let origin = relay_origin(public_origin)?;
            if !origin.starts_with("https://") {
                return Err(AppError::ChangeRefused(
                    "Enter an HTTPS public origin, without a path.",
                ));
            }
            Some(origin)
        };
        let id = uuid::Uuid::new_v4().simple().to_string();
        let url = local_url(port, &id);
        let secret = receiver::signing_secret()?;
        let _lock = self.access.lock().map_err(|_| BUSY)?;
        let mut rows = self.load()?;
        rows.retain(|row| row.bot != bot || row.incarnation == incarnation);
        if rows.len() >= MAX_CONNECTIONS {
            return Err(AppError::ChangeRefused(
                "Remove an existing connection before adding another.",
            ));
        }
        rows.push(Connection {
            bot: bot.into(),
            incarnation: incarnation.into(),
            token: secret.clone(),
            generation: 0,
            shared_id: None,
            github_grant: None,
            view: ConnectionView {
                url: public.map_or_else(|| url.clone(), |origin| format!("{origin}/hooks/{id}")),
                local_url: Some(url),
                id: id.clone(),
                relay: String::new(),
                kind: ConnectionKind::Generic,
                signing_version: Some(receiver::TIMESTAMPED),
                repo: String::new(),
                enabled: false,
                tested: false,
                recent: Vec::new(),
                shared: None,
                needs_repository_access: None,
            },
        });
        self.save(&rows)?;
        Ok((id, secret))
    }

    fn probe(&self, row: &Connection, port: u16) -> Result<(), AppError> {
        const BLOCKED: AppError =
            AppError::ChangeRefused("The local webhook test did not reach this bot's receiver.");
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
    ) -> Result<ConnectionUpdate, AppError> {
        self.mutate_with_receiver(bot, incarnation, action, None)
    }

    pub(super) fn mutate_with_receiver(
        &self,
        bot: &str,
        incarnation: &str,
        action: ConnectionAction,
        port: Option<u16>,
    ) -> Result<ConnectionUpdate, AppError> {
        let mut signing_secret = None;
        match action {
            ConnectionAction::List => {}
            ConnectionAction::Create {
                relay,
                token,
                kind,
                repo,
            } => {
                signing_secret =
                    Some(self.create(bot, incarnation, &relay, &token, (kind, &repo), None)?);
            }
            ConnectionAction::CreateGitHubEvents {
                relay,
                token,
                repository_id,
            } => {
                let grant = self.webhook_grant(incarnation, &repository_id)?;
                let repo = grant.name.clone();
                signing_secret = Some(self.create(
                    bot,
                    incarnation,
                    &relay,
                    &token,
                    (ConnectionKind::GithubEvents, &repo),
                    Some(grant),
                )?);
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
                    return Err(AppError::ChangeRefused(
                        "Remove an existing connection before adding another.",
                    ));
                }
                let mut view = source;
                view.id = receiver::signing_secret()?[..32].to_owned();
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
            ConnectionAction::CreateDirect { public_origin } => {
                let port =
                    port.ok_or(AppError::ChangeRefused("The bot receiver isn't running."))?;
                signing_secret = Some(
                    self.create_direct(bot, incarnation, &public_origin, port)?
                        .1,
                );
            }
            ConnectionAction::Refresh { id } => {
                let selected = self.get(bot, incarnation, &id)?;
                if selected.shared_id.is_none() {
                    self.refresh(&selected)?;
                }
            }
            action => {
                let (id, suffix, body) = match &action {
                    ConnectionAction::Test { id } => (id, "test", json!({})),
                    ConnectionAction::SetEnabled { id, enabled } => {
                        (id, "state", json!({"enabled":enabled}))
                    }
                    ConnectionAction::Rotate { id } => (id, "rotate", json!({})),
                    ConnectionAction::Remove { id } => (id, "remove", json!({})),
                    _ => return Err(FORMAT),
                };
                let probe = if matches!(action, ConnectionAction::Test { .. }) {
                    let snapshot = self.get(bot, incarnation, id)?;
                    if snapshot.view.local_url.is_some() {
                        self.probe(
                            &snapshot,
                            port.ok_or(AppError::ChangeRefused("The bot receiver isn't running."))?,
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
                    .position(|row| row.matches_bot(bot, incarnation) && row.view.id == *id)
                else {
                    return Err(AppError::ChangeRefused("Connection not found."));
                };
                if rows[index].shared_id.is_some() {
                    if !matches!(action, ConnectionAction::Remove { .. }) {
                        return Err(AppError::ChangeRefused(
                            "Manage this shared webhook from its original connection.",
                        ));
                    }
                    rows.remove(index);
                    self.save(&rows)?;
                    return Ok(ConnectionUpdate {
                        connections: self.views(rows, bot, incarnation, port),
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
                    return Err(AppError::ChangeRefused(
                        "Connect the repository before enabling this webhook.",
                    ));
                }
                let row = &mut rows[index];
                if row.view.local_url.is_some() {
                    row.generation = row.generation.wrapping_add(1);
                    match action {
                        ConnectionAction::Remove { .. } => {
                            rows.remove(index);
                        }
                        ConnectionAction::Rotate { .. } => {
                            let secret = receiver::signing_secret()?;
                            row.token.clone_from(&secret);
                            row.view.signing_version = Some(receiver::TIMESTAMPED);
                            row.view.enabled = false;
                            row.view.tested = false;
                            signing_secret = Some(secret);
                        }
                        ConnectionAction::SetEnabled { enabled, .. } => {
                            if enabled && (!row.view.tested || port.is_none()) {
                                return Err(AppError::ChangeRefused(
                                    "Test the local webhook before enabling it.",
                                ));
                            }
                            row.view.enabled = enabled;
                        }
                        ConnectionAction::Test { .. } => {
                            if probe != Some(row.generation.wrapping_sub(1)) {
                                return Err(AppError::ChangeRefused(
                                    "The webhook changed during its test. Try again.",
                                ));
                            }
                            row.view.tested = true;
                        }
                        _ => return Err(FORMAT),
                    }
                    self.save(&rows)?;
                    return Ok(ConnectionUpdate {
                        connections: self.views(rows, bot, incarnation, port),
                        signing_secret,
                    });
                }
                let uri = endpoint(row, suffix);
                let reply = self.call::<Value>(&uri, &row.token, Some(body))?;
                row.generation = row.generation.wrapping_add(1);
                match action {
                    ConnectionAction::Remove { .. } => {
                        rows.remove(index);
                    }
                    ConnectionAction::Rotate { .. } => {
                        let rotated: Rotated = serde_json::from_value(reply).map_err(|_| FORMAT)?;
                        if !valid_hex(&rotated.signing_secret, 64) {
                            return Err(FORMAT);
                        }
                        row.view.enabled = false;
                        row.view.tested = false;
                        row.view.signing_version =
                            checked_signing_version(row.view.kind, rotated.signing_version)?;
                        signing_secret = Some(rotated.signing_secret);
                    }
                    ConnectionAction::SetEnabled { enabled, .. } => {
                        if reply["enabled"].as_bool() != Some(enabled) {
                            return Err(FORMAT);
                        }
                        row.view.enabled = enabled;
                    }
                    ConnectionAction::Test { .. } => {
                        row.view.tested = true;
                        // A failed read-back is not a failed test; the next refresh may retry it.
                        if let Ok(readback) = self.call(&endpoint(row, ""), &row.token, None) {
                            apply_readback(&mut row.view, readback);
                        }
                    }
                    _ => return Err(FORMAT),
                }
                self.save(&rows)?;
                drop(_lock);
                self.notify_shared(id);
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
            let mut view = row.view;
            if let (Some(port), Some(stored)) = (port, &view.local_url) {
                let actual = local_url(port, &view.id);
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
pub(super) fn read_incarnation(folder: &Path) -> Result<Option<String>, AppError> {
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

pub(super) fn create_incarnation(folder: &Path) -> Result<String, AppError> {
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

fn checked_signing_version(
    kind: ConnectionKind,
    version: Option<u8>,
) -> Result<Option<u8>, AppError> {
    match (kind, version) {
        (_, None | Some(1)) => Ok(None),
        (ConnectionKind::Generic, Some(receiver::TIMESTAMPED)) => Ok(version),
        _ => Err(FORMAT),
    }
}

fn apply_readback(view: &mut ConnectionView, readback: Readback) -> bool {
    let mut changed_state = view.enabled != readback.enabled || view.tested != readback.tested;
    if readback.signing_version.is_some()
        && let Ok(version) = checked_signing_version(view.kind, readback.signing_version)
        && view.signing_version != version
    {
        view.signing_version = version;
        changed_state = true;
    }
    view.enabled = readback.enabled;
    view.tested = readback.tested;
    let mut recent = readback.deliveries;
    recent.sort_unstable_by_key(|item| std::cmp::Reverse(item.id));
    recent.dedup_by_key(|item| item.id);
    recent.truncate(MAX_RECENT);
    let recent: Vec<_> = recent
        .into_iter()
        .map(|item| ConnectionDelivery {
            id: item.id,
            at: item.at,
            kind: item.kind,
            run_id: item.run_id.map(|id| id.to_string()),
        })
        .collect();
    if view.recent == recent {
        changed_state
    } else {
        view.recent = recent;
        true
    }
}

const BUSY: AppError = AppError::ChangeRefused("Could not lock bot connections.");
const STORE: AppError = AppError::ChangeRefused("Could not read or save bot connections.");
const FORMAT: AppError = AppError::ChangeRefused("Invalid response from the bot relay.");

fn valid_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn endpoint(row: &Connection, suffix: &str) -> String {
    let uri = format!(
        "{}/v1/hooks/{}",
        row.view.relay,
        row.shared_id.as_deref().unwrap_or(&row.view.id)
    );
    if suffix.is_empty() {
        uri
    } else {
        format!("{uri}/{suffix}")
    }
}

fn relay_origin(value: &str) -> Result<String, AppError> {
    let refused = AppError::ChangeRefused(
        "Enter an HTTPS relay origin, or an HTTP loopback address for local testing.",
    );
    let url =
        Url::parse(value.trim()).map_err(|_| AppError::ChangeRefused("Invalid relay address."))?;
    let loopback = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    if url.host().is_none()
        || !(url.scheme() == "https" || url.scheme() == "http" && loopback)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(refused);
    }
    Ok(url.origin().ascii_serialization())
}

fn repo_name(value: &str) -> Result<String, AppError> {
    let Some((owner, repo)) = value.trim().split_once('/') else {
        return Err(AppError::ChangeRefused(
            "Enter the GitHub repository as owner/repository.",
        ));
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
        return Err(AppError::ChangeRefused(
            "Enter the GitHub repository as owner/repository.",
        ));
    }
    Ok(format!("{owner}/{repo}").to_ascii_lowercase())
}

#[tauri::command]
#[specta::specta]
pub async fn bots_connections(
    window: WebviewWindow,
    service: State<'_, Arc<BotConnections>>,
    root: State<'_, Arc<BotsRoot>>,
    triggers: State<'_, Arc<BotTriggers>>,
    bot_id: String,
    request: ConnectionAction,
) -> Result<ConnectionUpdate, IpcError> {
    if window.label() != "main" {
        return Err(
            AppError::ChangeRefused("Open the bot in Lynx to manage its connections.").into(),
        );
    }
    let root = Arc::clone(root.inner());
    let service = Arc::clone(service.inner());
    let triggers = Arc::clone(triggers.inner());
    run_blocking(move || {
        if matches!(
            request,
            ConnectionAction::Create {
                kind: ConnectionKind::GithubEvents,
                ..
            }
        ) {
            return Err(AppError::ChangeRefused(
                "Choose a repository granted to this bot.",
            ));
        }
        let folder = BotFolder::existing(&root.0, &bot_id)?;
        let marker = if matches!(
            request,
            ConnectionAction::Create { .. }
                | ConnectionAction::CreateDirect { .. }
                | ConnectionAction::CreateGitHubEvents { .. }
                | ConnectionAction::AttachGitHubEvents { .. }
        ) {
            create_incarnation(folder.dir())?
        } else {
            read_incarnation(folder.dir())?.unwrap_or_default()
        };
        let start = match &request {
            ConnectionAction::CreateDirect { .. } => true,
            ConnectionAction::Test { id } | ConnectionAction::SetEnabled { id, enabled: true } => {
                service.is_direct(&bot_id, &marker, id).unwrap_or(false)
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
        let mut update = service.mutate_with_receiver(&bot_id, &marker, request, port)?;
        if changed {
            service.notify_changed(&bot_id);
        }
        for view in update
            .connections
            .iter_mut()
            .filter(|view| view.local_url.is_some())
        {
            if let Ok(recent) = triggers.direct_recent(&view.id) {
                view.recent = recent;
            }
        }
        Ok(update)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    const TEST_MARKER: &str = "11111111111111111111111111111111";

    #[test]
    fn addresses_are_origins_without_credentials_or_remote_plaintext() {
        assert!(relay_origin("https://relay.example.com").is_ok());
        assert!(relay_origin("http://127.0.0.1:8921/").is_ok());
        for address in [
            "http://relay.example.com",
            "https://user@relay.example.com",
            "https://relay.example.com/path",
            "https://relay.example.com?q=x",
            "file://localhost/etc",
            "https://relay.example.com/#hidden",
        ] {
            assert!(relay_origin(address).is_err(), "{address}");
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
        let retired = Connection {
            bot: "ada".into(),
            incarnation: old.clone(),
            token: "fixture-secret".into(),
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
            },
        };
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
    #[ignore = "runs the separate Python relay over loopback"]
    fn connects_to_real_relay_and_mirrors_failed_github_run() {
        use ring::hmac;
        use std::io::{BufRead, BufReader};
        use std::process::{Child, Command, Stdio};

        struct RelayChild(Child);
        impl Drop for RelayChild {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let admin = "a".repeat(64);
        let script =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../services/bot-relay/relay.py");
        let process = Command::new("python3")
            .arg(script)
            .args(["--port", "0", "--database"])
            .arg(tmp.path().join("relay.sqlite"))
            .env("LYNX_RELAY_ADMIN_TOKEN", &admin)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut process = RelayChild(process);
        let stdout = process.0.stdout.take().unwrap();
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line).unwrap();
        let port: u16 = line.split_whitespace().last().unwrap().parse().unwrap();
        let relay = format!("http://127.0.0.1:{port}");
        let statefile = tmp.path().join("local.json");
        let service = BotConnections::new(statefile.clone());
        let created = service
            .mutate(
                "ada",
                TEST_MARKER,
                ConnectionAction::Create {
                    relay,
                    token: admin.clone(),
                    kind: ConnectionKind::Github,
                    repo: "lynx/example".into(),
                },
            )
            .unwrap();
        let first = &created.connections[0];
        let id = first.id.clone();
        let secret = created.signing_secret.unwrap();
        assert!(!first.enabled);
        assert!(!first.tested);
        assert!(
            service
                .mutate(
                    "other",
                    TEST_MARKER,
                    ConnectionAction::Refresh { id: id.clone() }
                )
                .is_err()
        );
        assert!(
            service
                .mutate(
                    "ada",
                    TEST_MARKER,
                    ConnectionAction::SetEnabled {
                        id: id.clone(),
                        enabled: true
                    }
                )
                .is_err()
        );
        let tested = service
            .mutate(
                "ada",
                TEST_MARKER,
                ConnectionAction::Test { id: id.clone() },
            )
            .unwrap();
        assert!(tested.connections[0].tested);
        assert!(tested.connections[0].recent[0].kind == DeliveryKind::Test);
        let enabled = service
            .mutate(
                "ada",
                TEST_MARKER,
                ConnectionAction::SetEnabled {
                    id: id.clone(),
                    enabled: true,
                },
            )
            .unwrap();
        assert!(enabled.connections[0].enabled);

        let send = |run: u32| {
            let body = json!({
                "action": "completed", "repository": {"full_name": "Lynx/Example"},
                "workflow_run": {"id": run, "conclusion": "failure", "name": "NOT TO BE SHOWN"},
            })
            .to_string();
            let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
            let sig: String = hmac::sign(&key, body.as_bytes())
                .as_ref()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            service
                .agent
                .post(&first.url)
                .header("X-GitHub-Event", "workflow_run")
                .header("X-Hub-Signature-256", format!("sha256={sig}"))
                .send(body)
                .unwrap()
                .status()
                .as_u16()
        };
        assert_eq!(send(1234), 202);
        assert_eq!(send(1234), 200); // Same signed bytes: deduplicated.
        let observed = service
            .mutate(
                "ada",
                TEST_MARKER,
                ConnectionAction::Refresh { id: id.clone() },
            )
            .unwrap();
        assert_eq!(observed.connections[0].recent.len(), 2);
        assert_eq!(
            observed.connections[0].recent[0].run_id.as_deref(),
            Some("1234")
        );
        assert!(observed.connections[0].recent[0].kind == DeliveryKind::Received);
        let persisted = fs::read_to_string(&statefile).unwrap();
        assert!(!persisted.contains(&admin));
        assert!(!persisted.contains(&secret));
        assert!(!persisted.contains("NOT TO BE SHOWN"));

        let paused = service
            .mutate(
                "ada",
                TEST_MARKER,
                ConnectionAction::SetEnabled {
                    id: id.clone(),
                    enabled: false,
                },
            )
            .unwrap();
        assert!(!paused.connections[0].enabled);
        assert_eq!(send(2345), 200);
        let observed = service
            .mutate("ada", TEST_MARKER, ConnectionAction::Refresh { id })
            .unwrap();
        assert_eq!(observed.connections[0].recent.len(), 2);
    }

    #[test]
    #[ignore = "runs a disposable signed webhook relay over loopback"]
    fn projected_webhooks_are_isolated_and_pause_survives_relay_outage_and_restart() {
        use super::super::bot_triggers::{self, BotTriggers, TriggerRequest, TriggerStatus};
        use rusqlite::Connection as Sqlite;
        use std::io::{BufRead, BufReader};
        use std::process::{Child, Command, Stdio};

        struct ChildRelay(Child);
        impl Drop for ChildRelay {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let root = tempfile::tempdir().unwrap();
        let admin = "b".repeat(64);
        let remote = root.path().join("relay.sqlite");
        let local = root.path().join("bot-triggers.sqlite");
        let script =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../services/bot-relay/relay.py");
        let start = |port: u16| {
            let mut child = ChildRelay(
                Command::new("python3")
                    .arg(&script)
                    .args(["--port", &port.to_string(), "--database"])
                    .arg(&remote)
                    .env("LYNX_RELAY_ADMIN_TOKEN", &admin)
                    .env("PYTHONDONTWRITEBYTECODE", "1")
                    .stdout(Stdio::piped())
                    .spawn()
                    .unwrap(),
            );
            let mut address = String::new();
            BufReader::new(child.0.stdout.take().unwrap())
                .read_line(&mut address)
                .unwrap();
            let port: u16 = address.split_whitespace().last().unwrap().parse().unwrap();
            (child, port)
        };
        let (relay, port) = start(0);
        let bots = root.path().join("bots");
        let bot_folder = BotFolder::open(&bots, "ada").unwrap();
        let owner = create_incarnation(bot_folder.dir()).unwrap();
        let connections = Arc::new(BotConnections::new(root.path().join("links.json")));
        let triggers = BotTriggers::new(bots.clone(), Arc::clone(&connections));
        let created = connections
            .mutate(
                "ada",
                &owner,
                ConnectionAction::Create {
                    relay: format!("http://127.0.0.1:{port}"),
                    token: admin.clone(),
                    kind: ConnectionKind::Generic,
                    repo: String::new(),
                },
            )
            .unwrap();
        let source = &created.connections[0];
        let secret = created.signing_secret.as_deref().unwrap();
        connections
            .mutate(
                "ada",
                &owner,
                ConnectionAction::Test {
                    id: source.id.clone(),
                },
            )
            .unwrap();
        connections
            .mutate(
                "ada",
                &owner,
                ConnectionAction::SetEnabled {
                    id: source.id.clone(),
                    enabled: true,
                },
            )
            .unwrap();
        let deliver = |delivery: u32, status: &str| {
            let json = json!({"event_id":format!("test-{delivery}"),"status":status, "service":"API_SELECTED",
                "worker":"WORKER_SELECTED","token":"DO_NOT_KEEP_TOKEN", "instruction":"DO_NOT_KEEP_INSTRUCTION"}).to_string();
            let timestamp = receiver::timestamp_now();
            connections
                .agent
                .post(&source.url)
                .header(receiver::TIMESTAMP, &timestamp)
                .header(
                    "X-Hub-Signature-256",
                    receiver::signature(secret, Some(&timestamp), json.as_bytes()),
                )
                .send(json)
                .unwrap()
                .status()
                .as_u16()
        };
        let save = |name, status, fields| {
            let view = triggers.handle("ada", TriggerRequest::Save {
                id: None, config: serde_json::from_value(json!({
                    "name":name,"sourceId":source.id,"events":["webhook.received"],
                    "targetBranch":null,"label":null,"ignoreDrafts":false,"instructions":"Only report.","skill":null,
                    "webhookPayload":{"filters":[{"path":"/status","op":"equals","value":{"kind":"string","value":status}}],
                        "contextPaths": [fields]},
                })).unwrap(),
            }).unwrap();
            serde_json::to_value(view).unwrap()["triggers"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(deliver(1, "authed"), 202);
        let service_id = save("Service", "authed", "/service");
        let worker_id = save("Worker", "authed", "/worker");
        for id in [&service_id, &worker_id] {
            triggers
                .handle(
                    "ada",
                    TriggerRequest::Enable {
                        id: id.clone(),
                        enabled: true,
                    },
                )
                .unwrap();
        }
        let old_revision: String = Sqlite::open(&local)
            .unwrap()
            .query_row(
                "SELECT revision FROM rules WHERE id=?1",
                [&service_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(deliver(2, "blocked"), 202);
        assert_eq!(deliver(3, "authed"), 202);
        assert_eq!(deliver(3, "authed"), 200);
        for rule in triggers.active().unwrap() {
            triggers.collect(&rule).unwrap();
        }
        let mut contexts = Vec::new();
        for _ in 0..2 {
            let job = triggers.claim().unwrap().unwrap();
            let prompt = bot_triggers::prompt(&job.config, &job.event, bot_folder.dir()).unwrap();
            let (field, excluded) = if job.config.name == "Service" {
                ("API_SELECTED", "WORKER_SELECTED")
            } else {
                ("WORKER_SELECTED", "API_SELECTED")
            };
            assert!(prompt.contains(field));
            for excluded in [
                excluded,
                "DO_NOT_KEEP_TOKEN",
                "DO_NOT_KEEP_INSTRUCTION",
                "\"authed\"",
            ] {
                assert!(!prompt.contains(excluded));
            }
            let stored: String = Sqlite::open(&local)
                .unwrap()
                .query_row("SELECT event FROM jobs WHERE id=?1", [&job.id], |r| {
                    r.get(0)
                })
                .unwrap();
            assert!(
                stored.contains(field)
                    && !stored.contains(excluded)
                    && !stored.contains("DO_NOT_KEEP")
            );
            contexts.push(field);
            triggers
                .finish(&job, TriggerStatus::Succeeded, None)
                .unwrap();
        }
        assert_eq!(contexts, ["API_SELECTED", "WORKER_SELECTED"]);
        assert!(triggers.claim().unwrap().is_none());
        assert!(
            !fs::read(&remote)
                .unwrap()
                .windows(11)
                .any(|x| x == b"DO_NOT_KEEP")
        );

        drop(relay);
        let paused = triggers
            .handle(
                "ada",
                TriggerRequest::Enable {
                    id: service_id.clone(),
                    enabled: false,
                },
            )
            .unwrap();
        let paused = serde_json::to_value(paused).unwrap();
        assert_eq!(paused["projectionCleanupPending"], true);
        assert_eq!(paused["triggers"][0]["enabled"], false);
        triggers
            .handle("ada", TriggerRequest::Remove { id: worker_id })
            .unwrap();
        triggers.flush_projection_cleanup().unwrap();
        assert!(triggers.active().unwrap().is_empty());
        drop(triggers);

        let (_relay, _) = start(port);
        let restarted = BotTriggers::new(bots, Arc::clone(&connections));
        restarted.recover().unwrap();
        assert!(restarted.claim().unwrap().is_none());
        Sqlite::open(&local)
            .unwrap()
            .execute("UPDATE projection_cleanup SET retry_at=0", [])
            .unwrap();
        for _ in 0..2 {
            restarted.flush_projection_cleanup().unwrap();
        }
        let view =
            serde_json::to_value(restarted.handle("ada", TriggerRequest::List).unwrap()).unwrap();
        assert_eq!(view["projectionCleanupPending"], Value::Null);
        assert!(
            connections
                .trigger_feed_for(
                    "ada",
                    &owner,
                    &source.id,
                    0,
                    Some(ProjectionKey {
                        rule: &service_id,
                        revision: &old_revision
                    })
                )
                .is_err()
        );
        assert_eq!(deliver(4, "authed"), 202);
        assert!(restarted.claim().unwrap().is_none());
        assert!(
            Sqlite::open(remote)
                .unwrap()
                .query_row("SELECT COUNT(*) FROM webhook_projections", [], |r| r
                    .get::<_, i64>(0))
                .is_ok_and(|count| count == 0)
        );
    }
}
