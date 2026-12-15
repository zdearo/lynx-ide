//! The persistent registry of logical browser instances and tabs. A tab has a stable string id that
//! is independent of the live engine `PageId`; the live id is bound only while the page exists in
//! this run. Tabs restore lazily: the registry remembers their address and title, never cookies,
//! page contents, form values, control holds or bot thread links, and restoring a tab does not
//! assign it to an agent. Personal instances are private and can never become agent tabs.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;
use url::Url;
use uuid::Uuid;

use super::browser_error::BrowserError;
use super::page_control::Holder;
use super::page_owner::PageOwner;

pub const DEFAULT_PROFILE_ID: &str = "default";
pub const DEFAULT_TAB_TITLE: &str = "New tab";
pub const MAX_TITLE_CHARS: usize = 200;
const MAX_PROFILE_ID_CHARS: usize = 64;

/// One logical browser window/group of tabs, as the interface lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BrowserInstanceInfo {
    pub id: String,
    pub owner: PageOwner,
    pub title: String,
    /// The logical profile this instance uses. Profiles isolate storage in later waves; here it is
    /// a stable label that duplicate/split operations carry.
    pub profile_id: String,
    pub selected_tab_id: Option<String>,
    /// The tab assigned to the owner's agents, kept separate from ownership. Always None for a
    /// personal instance.
    pub agent_tab_id: Option<String>,
    pub tabs: Vec<BrowserTabInfo>,
    pub created_at: u32,
    pub updated_at: u32,
}

/// One logical tab of an instance. Its id never changes; `page` is the current live `PageId`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTabInfo {
    pub id: String,
    pub instance_id: String,
    pub position: u32,
    pub title: String,
    pub url: String,
    /// The live engine page bound to this tab in the current run, if it has been opened.
    pub page: Option<u32>,
    pub selected: bool,
    /// Whether the live page is the owner's active agent tab in this run.
    pub agent_page: bool,
    pub created_at: u32,
    pub updated_at: u32,
}

/// An explicit engine viewport for one page, set by a tool instead of the person's surface canvas.
/// The engine keeps this size even while the surface canvas changes; the canvas scales the frames.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PageViewport {
    pub width: u32,
    pub height: u32,
    pub device_scale_factor: f32,
}

/// The per-page state of a logical tab. A tab whose `page` is None is a persisted, lazily
/// restorable tab: it has an address and title but no engine page or privileged state yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTabState {
    pub tab_id: String,
    pub instance_id: String,
    pub owner: PageOwner,
    pub page: Option<u32>,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub error: Option<String>,
    pub detached: bool,
    pub agent: Option<String>,
    pub holder: Option<Holder>,
    /// Whether the agent may read the page now. It is false once the person typed, navigated or
    /// took the page, until the agent navigates to a page of its own or the person shares the page.
    pub agent_reads_page: bool,
    pub agent_page: bool,
    pub open: bool,
    pub zoom_percent: f64,
    pub muted: bool,
    /// The explicit engine viewport a tool set for this tab. None means the engine follows the
    /// person's surface canvas.
    pub viewport: Option<PageViewport>,
    /// The worker session that created this tab, if it belongs to one. None for the person's tabs.
    pub owner_session_id: Option<String>,
    /// The members this tab is shared with right now.
    pub shared_member_ids: Vec<String>,
}

/// Everything the registry knows, for a first paint or reconciliation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BrowserRegistrySnapshot {
    pub instances: Vec<BrowserInstanceInfo>,
    pub tabs: Vec<BrowserTabState>,
}

/// Sent when instances, tab order, selection or persisted tab metadata change.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BrowserRegistryChanged {
    pub instances: Vec<BrowserInstanceInfo>,
}

/// Sent when one logical tab's live page state changes (or when it is opened/restored).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTabStateChanged {
    pub state: BrowserTabState,
}

/// Persisted instance row, also used in memory. No live PageId or secret is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserInstanceRow {
    pub id: String,
    pub owner: PageOwner,
    pub title: String,
    pub profile_id: String,
    pub selected_tab_id: Option<String>,
    pub agent_tab_id: Option<String>,
    pub created_at: u32,
    pub updated_at: u32,
}

/// Persisted tab row, also used in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserTabRow {
    pub id: String,
    pub instance_id: String,
    pub position: u32,
    pub title: String,
    pub url: String,
    pub created_at: u32,
    pub updated_at: u32,
}

/// Splits an owner into the two columns the database stores.
pub(crate) fn owner_columns(owner: &PageOwner) -> (&'static str, String) {
    match owner {
        PageOwner::Personal => ("personal", String::new()),
        PageOwner::Workspace { worktree_path } => ("workspace", worktree_path.clone()),
        PageOwner::Bot { id } => ("bot", id.clone()),
    }
}

/// Rebuilds an owner from the database columns.
pub(crate) fn owner_from_columns(kind: &str, id: &str) -> Result<PageOwner, String> {
    match kind {
        "personal" if id.is_empty() => Ok(PageOwner::Personal),
        "workspace" if !id.is_empty() => Ok(PageOwner::Workspace {
            worktree_path: id.to_owned(),
        }),
        "bot" if !id.is_empty() => Ok(PageOwner::Bot { id: id.to_owned() }),
        other => Err(format!(
            "unknown or incomplete browser owner kind {other:?}"
        )),
    }
}

pub fn normalize_title(input: &str) -> Result<String, BrowserError> {
    let title = input.trim();
    if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
        return Err(BrowserError::InvalidTitle);
    }
    if title.chars().any(char::is_control) {
        return Err(BrowserError::InvalidTitle);
    }
    Ok(title.to_owned())
}

/// Page titles are data from a web page: keep them usable but never fail a page event for them.
pub fn display_title(input: &str) -> String {
    let title: String = input
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    title.trim().chars().take(MAX_TITLE_CHARS).collect()
}

pub fn normalize_profile_id(input: Option<&str>) -> Result<String, BrowserError> {
    let Some(raw) = input else {
        return Ok(DEFAULT_PROFILE_ID.to_owned());
    };
    let value = raw.trim();
    if value.is_empty() {
        return Ok(DEFAULT_PROFILE_ID.to_owned());
    }
    if value == "."
        || value == ".."
        || value.chars().count() > MAX_PROFILE_ID_CHARS
        || !value.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '-' | '_' | '.')
        })
    {
        return Err(BrowserError::InvalidProfileId);
    }
    Ok(value.to_owned())
}

/// What may be written to disk for an address: no user info, query or fragment, only web pages or
/// a blank tab. The live address in memory may still carry them until it is persisted.
pub fn persisted_address(address: &str) -> String {
    if address.is_empty() {
        return String::new();
    }
    if address == "about:blank" {
        return address.to_owned();
    }
    let Ok(mut parsed) = Url::parse(address) else {
        return String::new();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return String::new();
    }
    let _ = parsed.set_password(None);
    let _ = parsed.set_username("");
    parsed.set_query(None);
    parsed.set_fragment(None);
    parsed.to_string()
}

pub fn default_instance_title(owner: &PageOwner) -> String {
    match owner {
        PageOwner::Personal => "Personal".to_owned(),
        PageOwner::Workspace { worktree_path } => std::path::Path::new(worktree_path)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("Project")
            .to_owned(),
        PageOwner::Bot { id } => id.clone(),
    }
}

/// In-memory view of the persisted registry, with the live page bindings for this run.
#[derive(Debug, Clone, Default)]
pub struct BrowserRegistry {
    instances: BTreeMap<String, BrowserInstanceRow>,
    instance_order: Vec<String>,
    tabs: BTreeMap<String, BrowserTabRow>,
    tab_order: HashMap<String, Vec<String>>,
    page_tabs: HashMap<u32, String>,
    tab_pages: HashMap<String, u32>,
}

impl BrowserRegistry {
    pub fn load(instances: Vec<BrowserInstanceRow>, tabs: Vec<BrowserTabRow>) -> Self {
        let mut registry = Self::default();
        let mut instances = instances;
        instances.sort_by_key(|instance| instance.created_at);
        for mut instance in instances {
            if instance.owner.is_personal() {
                instance.agent_tab_id = None;
            }
            instance.profile_id = normalize_profile_id(Some(&instance.profile_id))
                .unwrap_or_else(|_| DEFAULT_PROFILE_ID.to_owned());
            registry.instance_order.push(instance.id.clone());
            registry.tab_order.insert(instance.id.clone(), Vec::new());
            registry.instances.insert(instance.id.clone(), instance);
        }
        let mut tabs = tabs;
        tabs.sort_by_key(|tab| (tab.position, tab.created_at));
        for mut tab in tabs {
            if !registry.instances.contains_key(&tab.instance_id) {
                continue;
            }
            tab.url = persisted_address(&tab.url);
            tab.title = display_title(&tab.title);
            let id = tab.id.clone();
            registry.tabs.insert(id.clone(), tab.clone());
            if let Some(order) = registry.tab_order.get_mut(&tab.instance_id) {
                order.push(id);
            }
        }
        let instance_ids: Vec<String> = registry.instance_order.clone();
        let mut agent_owners: Vec<PageOwner> = Vec::new();
        for instance_id in instance_ids {
            registry.renumber(&instance_id);
            registry.repair_selection(&instance_id);
            let duplicate_agent = registry
                .instances
                .get(&instance_id)
                .is_some_and(|instance| {
                    instance.agent_tab_id.is_some() && agent_owners.contains(&instance.owner)
                });
            if duplicate_agent {
                if let Some(instance) = registry.instances.get_mut(&instance_id) {
                    instance.agent_tab_id = None;
                }
            } else if let Some(owner) = registry
                .instances
                .get(&instance_id)
                .filter(|instance| instance.agent_tab_id.is_some())
                .map(|instance| instance.owner.clone())
            {
                agent_owners.push(owner);
            }
        }
        registry
    }

    pub fn rows(&self) -> (Vec<BrowserInstanceRow>, Vec<BrowserTabRow>) {
        let instances = self
            .instance_order
            .iter()
            .filter_map(|id| self.instances.get(id).cloned())
            .collect();
        let tabs = self
            .instance_order
            .iter()
            .flat_map(|instance_id| {
                self.tab_order
                    .get(instance_id)
                    .into_iter()
                    .flatten()
                    .filter_map(|tab_id| {
                        self.tabs.get(tab_id).map(|tab| {
                            let mut persisted = tab.clone();
                            persisted.url = persisted_address(&persisted.url);
                            persisted
                        })
                    })
            })
            .collect();
        (instances, tabs)
    }

    pub fn instance(&self, id: &str) -> Option<&BrowserInstanceRow> {
        self.instances.get(id)
    }

    pub fn tab(&self, id: &str) -> Option<&BrowserTabRow> {
        self.tabs.get(id)
    }

    pub fn instances(&self) -> Vec<&BrowserInstanceRow> {
        self.instance_order
            .iter()
            .filter_map(|id| self.instances.get(id))
            .collect()
    }

    pub fn tab_ids_of(&self, instance_id: &str) -> Vec<String> {
        self.tab_order.get(instance_id).cloned().unwrap_or_default()
    }

    pub fn tabs_of(&self, instance_id: &str) -> Vec<&BrowserTabRow> {
        self.tab_order
            .get(instance_id)
            .into_iter()
            .flatten()
            .filter_map(|tab_id| self.tabs.get(tab_id))
            .collect()
    }

    pub fn tab_id_for_page(&self, page: u32) -> Option<&str> {
        self.page_tabs.get(&page).map(String::as_str)
    }

    pub fn page_for_tab(&self, tab_id: &str) -> Option<u32> {
        self.tab_pages.get(tab_id).copied()
    }

    pub fn bind_page(&mut self, tab_id: &str, page: u32) {
        if let Some(previous) = self.tab_pages.insert(tab_id.to_owned(), page) {
            self.page_tabs.remove(&previous);
        }
        if let Some(previous) = self.page_tabs.insert(page, tab_id.to_owned()) {
            self.tab_pages.remove(&previous);
        }
    }

    pub fn unbind_page(&mut self, page: u32) -> Option<String> {
        let tab_id = self.page_tabs.remove(&page)?;
        self.tab_pages.remove(&tab_id);
        Some(tab_id)
    }

    pub fn clear_page_bindings(&mut self) {
        self.page_tabs.clear();
        self.tab_pages.clear();
    }

    pub fn find_instance_for_owner(&self, owner: &PageOwner) -> Option<&BrowserInstanceRow> {
        self.instances()
            .into_iter()
            .filter(|instance| &instance.owner == owner)
            .max_by(|a, b| {
                a.updated_at
                    .cmp(&b.updated_at)
                    .then_with(|| a.created_at.cmp(&b.created_at))
                    .then_with(|| a.id.cmp(&b.id))
            })
    }

    pub fn create_instance(
        &mut self,
        owner: PageOwner,
        title: Option<String>,
        profile_id: Option<String>,
        now: u32,
    ) -> Result<BrowserInstanceRow, BrowserError> {
        let title = match title {
            Some(title) => normalize_title(&title)?,
            None => default_instance_title(&owner),
        };
        let profile_id = normalize_profile_id(profile_id.as_deref())?;
        let id = Uuid::new_v4().to_string();
        let instance = BrowserInstanceRow {
            id: id.clone(),
            owner,
            title,
            profile_id,
            selected_tab_id: None,
            agent_tab_id: None,
            created_at: now,
            updated_at: now,
        };
        self.instances.insert(id.clone(), instance.clone());
        self.instance_order.push(id.clone());
        self.tab_order.insert(id, Vec::new());
        Ok(instance)
    }

    pub fn insert_tab(
        &mut self,
        instance_id: &str,
        url: String,
        title: Option<String>,
        position: Option<usize>,
        now: u32,
    ) -> Result<BrowserTabRow, BrowserError> {
        if !self.instances.contains_key(instance_id) {
            return Err(BrowserError::InstanceNotFound(instance_id.to_owned()));
        }
        let title = match title {
            Some(title) if !title.trim().is_empty() => normalize_title(&title)?,
            _ => DEFAULT_TAB_TITLE.to_owned(),
        };
        let id = Uuid::new_v4().to_string();
        let row = BrowserTabRow {
            id: id.clone(),
            instance_id: instance_id.to_owned(),
            position: 0,
            title,
            url,
            created_at: now,
            updated_at: now,
        };
        self.tabs.insert(id.clone(), row);
        let order = self.tab_order.entry(instance_id.to_owned()).or_default();
        let index = position.unwrap_or(order.len()).min(order.len());
        order.insert(index, id.clone());
        self.renumber(instance_id);
        if let Some(instance) = self.instances.get_mut(instance_id) {
            instance.updated_at = now;
            if instance.selected_tab_id.is_none() {
                instance.selected_tab_id = Some(id.clone());
            }
        }
        self.tabs
            .get(&id)
            .cloned()
            .ok_or_else(|| BrowserError::TabNotFound(id))
    }

    pub fn remove_tab(&mut self, tab_id: &str, now: u32) -> Option<BrowserTabRow> {
        let tab = self.tabs.remove(tab_id)?;
        if let Some(page) = self.tab_pages.remove(tab_id) {
            self.page_tabs.remove(&page);
        }
        if let Some(order) = self.tab_order.get_mut(&tab.instance_id) {
            order.retain(|id| id != tab_id);
        }
        self.renumber(&tab.instance_id);
        if let Some(instance) = self.instances.get_mut(&tab.instance_id) {
            if instance.selected_tab_id.as_deref() == Some(tab_id) {
                instance.selected_tab_id = self
                    .tab_order
                    .get(&tab.instance_id)
                    .and_then(|order| order.first())
                    .cloned();
            }
            if instance.agent_tab_id.as_deref() == Some(tab_id) {
                instance.agent_tab_id = None;
            }
            instance.updated_at = now;
        }
        Some(tab)
    }

    pub fn remove_instance(
        &mut self,
        instance_id: &str,
    ) -> Option<(BrowserInstanceRow, Vec<BrowserTabRow>)> {
        let instance = self.instances.remove(instance_id)?;
        self.instance_order.retain(|id| id != instance_id);
        let tab_ids = self.tab_order.remove(instance_id).unwrap_or_default();
        let mut removed = Vec::new();
        for tab_id in tab_ids {
            if let Some(tab) = self.tabs.remove(&tab_id) {
                if let Some(page) = self.tab_pages.remove(&tab_id) {
                    self.page_tabs.remove(&page);
                }
                removed.push(tab);
            }
        }
        Some((instance, removed))
    }

    pub fn rename_instance(
        &mut self,
        instance_id: &str,
        title: &str,
        now: u32,
    ) -> Result<BrowserInstanceRow, BrowserError> {
        let title = normalize_title(title)?;
        let instance = self
            .instances
            .get_mut(instance_id)
            .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.to_owned()))?;
        instance.title = title;
        instance.updated_at = now;
        Ok(instance.clone())
    }

    pub fn rename_tab(
        &mut self,
        tab_id: &str,
        title: &str,
        now: u32,
    ) -> Result<BrowserTabRow, BrowserError> {
        let title = normalize_title(title)?;
        let tab = self
            .tabs
            .get_mut(tab_id)
            .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
        tab.title = title;
        tab.updated_at = now;
        let instance_id = tab.instance_id.clone();
        if let Some(instance) = self.instances.get_mut(&instance_id) {
            instance.updated_at = now;
        }
        Ok(tab.clone())
    }

    pub fn note_tab_page(
        &mut self,
        tab_id: &str,
        url: Option<&str>,
        title: Option<&str>,
        now: u32,
    ) -> bool {
        let Some(tab) = self.tabs.get_mut(tab_id) else {
            return false;
        };
        let mut changed = false;
        if let Some(url) = url {
            let url = url.to_owned();
            if tab.url != url {
                tab.url = url;
                changed = true;
            }
        }
        if let Some(title) = title {
            let title = display_title(title);
            if tab.title != title {
                tab.title = title;
                changed = true;
            }
        }
        if !changed {
            return false;
        }
        tab.updated_at = now;
        let instance_id = tab.instance_id.clone();
        if let Some(instance) = self.instances.get_mut(&instance_id) {
            instance.updated_at = now;
        }
        true
    }

    pub fn select_tab(
        &mut self,
        instance_id: &str,
        tab_id: Option<&str>,
        now: u32,
    ) -> Result<BrowserTabRow, BrowserError> {
        let chosen = match tab_id {
            Some(tab_id) => tab_id.to_owned(),
            None => self
                .instances
                .get(instance_id)
                .and_then(|instance| instance.selected_tab_id.clone())
                .or_else(|| {
                    self.tab_order
                        .get(instance_id)
                        .and_then(|order| order.first())
                        .cloned()
                })
                .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.to_owned()))?,
        };
        let tab = self
            .tabs
            .get(&chosen)
            .cloned()
            .ok_or_else(|| BrowserError::TabNotFound(chosen.clone()))?;
        if tab.instance_id != instance_id {
            return Err(BrowserError::TabNotInInstance(chosen));
        }
        let instance = self
            .instances
            .get_mut(instance_id)
            .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.to_owned()))?;
        instance.selected_tab_id = Some(chosen);
        instance.updated_at = now;
        Ok(tab)
    }

    pub fn assign_agent_tab(
        &mut self,
        owner: &PageOwner,
        tab_id: &str,
        now: u32,
    ) -> Result<(), BrowserError> {
        if owner.is_personal() {
            return Err(BrowserError::PersonalPagePrivate);
        }
        let tab = self
            .tabs
            .get(tab_id)
            .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
        let instance_id = tab.instance_id.clone();
        let instance = self
            .instances
            .get(&instance_id)
            .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.clone()))?;
        if &instance.owner != owner {
            return Err(BrowserError::OwnerMismatch);
        }
        let other_ids: Vec<String> = self
            .instances
            .values()
            .filter(|instance| &instance.owner == owner && instance.id != instance_id)
            .filter(|instance| instance.agent_tab_id.is_some())
            .map(|instance| instance.id.clone())
            .collect();
        for id in other_ids {
            if let Some(other) = self.instances.get_mut(&id) {
                other.agent_tab_id = None;
                other.updated_at = now;
            }
        }
        if let Some(instance) = self.instances.get_mut(&instance_id) {
            instance.agent_tab_id = Some(tab_id.to_owned());
            instance.updated_at = now;
        }
        Ok(())
    }

    pub fn move_tab(
        &mut self,
        tab_id: &str,
        target_instance_id: &str,
        position: Option<usize>,
        now: u32,
    ) -> Result<(), BrowserError> {
        let tab = self
            .tabs
            .get(tab_id)
            .cloned()
            .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
        let target = self
            .instances
            .get(target_instance_id)
            .ok_or_else(|| BrowserError::InstanceNotFound(target_instance_id.to_owned()))?;
        let source_instance = self
            .instances
            .get(&tab.instance_id)
            .ok_or_else(|| BrowserError::InstanceNotFound(tab.instance_id.clone()))?;
        if source_instance.owner != target.owner {
            return Err(BrowserError::OwnerMismatch);
        }
        if source_instance.profile_id != target.profile_id {
            return Err(BrowserError::ProfileMismatch);
        }
        let owner = source_instance.owner.clone();
        let was_agent = source_instance.agent_tab_id.as_deref() == Some(tab_id);
        let source_id = tab.instance_id.clone();
        if source_id == target_instance_id {
            if let Some(order) = self.tab_order.get_mut(target_instance_id) {
                order.retain(|id| id != tab_id);
                let index = position.unwrap_or(order.len()).min(order.len());
                order.insert(index, tab_id.to_owned());
                self.renumber(target_instance_id);
            }
            if let Some(instance) = self.instances.get_mut(target_instance_id) {
                instance.updated_at = now;
            }
            return Ok(());
        }
        if let Some(order) = self.tab_order.get_mut(&source_id) {
            order.retain(|id| id != tab_id);
        }
        self.renumber(&source_id);
        if let Some(source) = self.instances.get_mut(&source_id) {
            if source.selected_tab_id.as_deref() == Some(tab_id) {
                source.selected_tab_id = self
                    .tab_order
                    .get(&source_id)
                    .and_then(|order| order.first())
                    .cloned();
            }
            if source.agent_tab_id.as_deref() == Some(tab_id) {
                source.agent_tab_id = None;
            }
            source.updated_at = now;
        }
        if let Some(tab) = self.tabs.get_mut(tab_id) {
            tab.instance_id = target_instance_id.to_owned();
            tab.updated_at = now;
        }
        let order = self
            .tab_order
            .entry(target_instance_id.to_owned())
            .or_default();
        let index = position.unwrap_or(order.len()).min(order.len());
        order.insert(index, tab_id.to_owned());
        self.renumber(target_instance_id);
        if let Some(target) = self.instances.get_mut(target_instance_id) {
            if target.selected_tab_id.is_none() {
                target.selected_tab_id = Some(tab_id.to_owned());
            }
            target.updated_at = now;
        }
        if was_agent && !owner.is_personal() {
            let others: Vec<String> = self
                .instances
                .values()
                .filter(|instance| {
                    instance.owner == owner
                        && instance.id != target_instance_id
                        && instance.agent_tab_id.is_some()
                })
                .map(|instance| instance.id.clone())
                .collect();
            for id in others {
                if let Some(other) = self.instances.get_mut(&id) {
                    other.agent_tab_id = None;
                    other.updated_at = now;
                }
            }
            if let Some(target) = self.instances.get_mut(target_instance_id) {
                target.agent_tab_id = Some(tab_id.to_owned());
                target.updated_at = now;
            }
        }
        Ok(())
    }

    pub fn duplicate_tab(&mut self, tab_id: &str, now: u32) -> Result<BrowserTabRow, BrowserError> {
        let source = self
            .tabs
            .get(tab_id)
            .cloned()
            .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
        let new_id = Uuid::new_v4().to_string();
        let duplicate = BrowserTabRow {
            id: new_id.clone(),
            instance_id: source.instance_id.clone(),
            position: 0,
            title: source.title.clone(),
            url: source.url.clone(),
            created_at: now,
            updated_at: now,
        };
        self.tabs.insert(new_id.clone(), duplicate);
        if let Some(order) = self.tab_order.get_mut(&source.instance_id) {
            let index = order
                .iter()
                .position(|id| id == tab_id)
                .map_or(order.len(), |position| position + 1);
            order.insert(index, new_id.clone());
        }
        self.renumber(&source.instance_id);
        if let Some(instance) = self.instances.get_mut(&source.instance_id) {
            instance.updated_at = now;
        }
        self.tabs
            .get(&new_id)
            .cloned()
            .ok_or_else(|| BrowserError::TabNotFound(new_id))
    }

    pub fn duplicate_instance(
        &mut self,
        instance_id: &str,
        now: u32,
    ) -> Result<BrowserInstanceRow, BrowserError> {
        let source = self
            .instances
            .get(instance_id)
            .cloned()
            .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.to_owned()))?;
        let source_tab_ids = self.tab_order.get(instance_id).cloned().unwrap_or_default();
        let new_id = Uuid::new_v4().to_string();
        let mut duplicate = BrowserInstanceRow {
            id: new_id.clone(),
            owner: source.owner.clone(),
            title: source.title.clone(),
            profile_id: source.profile_id.clone(),
            selected_tab_id: None,
            agent_tab_id: None,
            created_at: now,
            updated_at: now,
        };
        self.instances.insert(new_id.clone(), duplicate.clone());
        self.instance_order.push(new_id.clone());
        let mut new_order = Vec::with_capacity(source_tab_ids.len());
        let mut new_selected = None;
        for source_tab_id in source_tab_ids {
            let Some(source_tab) = self.tabs.get(&source_tab_id).cloned() else {
                continue;
            };
            let new_tab_id = Uuid::new_v4().to_string();
            if source.selected_tab_id.as_deref() == Some(source_tab_id.as_str()) {
                new_selected = Some(new_tab_id.clone());
            }
            let tab = BrowserTabRow {
                id: new_tab_id.clone(),
                instance_id: new_id.clone(),
                position: 0,
                title: source_tab.title,
                url: source_tab.url,
                created_at: now,
                updated_at: now,
            };
            self.tabs.insert(new_tab_id.clone(), tab);
            new_order.push(new_tab_id);
        }
        self.tab_order.insert(new_id.clone(), new_order);
        if let Some(instance) = self.instances.get_mut(&new_id) {
            instance.selected_tab_id = new_selected;
        }
        self.renumber(&new_id);
        self.repair_selection(&new_id);
        if let Some(instance) = self.instances.get(&new_id) {
            duplicate.selected_tab_id = instance.selected_tab_id.clone();
            duplicate.updated_at = instance.updated_at;
        }
        Ok(duplicate)
    }

    pub fn split_tab(
        &mut self,
        tab_id: &str,
        title: Option<String>,
        profile_id: Option<String>,
        now: u32,
    ) -> Result<BrowserInstanceRow, BrowserError> {
        let tab = self
            .tabs
            .get(tab_id)
            .cloned()
            .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
        let source = self
            .instances
            .get(&tab.instance_id)
            .cloned()
            .ok_or_else(|| BrowserError::InstanceNotFound(tab.instance_id.clone()))?;
        let new_title = match title {
            Some(title) => normalize_title(&title)?,
            None => source.title.clone(),
        };
        let profile = match profile_id {
            Some(profile) => normalize_profile_id(Some(&profile))?,
            None => source.profile_id.clone(),
        };
        if profile != source.profile_id {
            return Err(BrowserError::ProfileMismatch);
        }
        let new_id = Uuid::new_v4().to_string();
        let owner = source.owner.clone();
        let was_agent = !owner.is_personal() && source.agent_tab_id.as_deref() == Some(tab_id);
        let new_instance = BrowserInstanceRow {
            id: new_id.clone(),
            owner: owner.clone(),
            title: new_title,
            profile_id: profile,
            selected_tab_id: Some(tab_id.to_owned()),
            agent_tab_id: was_agent.then(|| tab_id.to_owned()),
            created_at: now,
            updated_at: now,
        };
        self.instances.insert(new_id.clone(), new_instance.clone());
        self.instance_order.push(new_id.clone());

        if let Some(order) = self.tab_order.get_mut(&tab.instance_id) {
            order.retain(|id| id != tab_id);
        }
        self.renumber(&tab.instance_id);
        if let Some(source) = self.instances.get_mut(&tab.instance_id) {
            if source.selected_tab_id.as_deref() == Some(tab_id) {
                source.selected_tab_id = self
                    .tab_order
                    .get(&tab.instance_id)
                    .and_then(|order| order.first())
                    .cloned();
            }
            if source.agent_tab_id.as_deref() == Some(tab_id) {
                source.agent_tab_id = None;
            }
            source.updated_at = now;
        }
        if let Some(tab) = self.tabs.get_mut(tab_id) {
            tab.instance_id = new_id.clone();
            tab.updated_at = now;
        }
        self.tab_order
            .insert(new_id.clone(), vec![tab_id.to_owned()]);
        self.renumber(&new_id);
        self.repair_selection(&new_id);
        if was_agent {
            let others: Vec<String> = self
                .instances
                .values()
                .filter(|instance| {
                    instance.owner == owner
                        && instance.id != new_id
                        && instance.agent_tab_id.is_some()
                })
                .map(|instance| instance.id.clone())
                .collect();
            for id in others {
                if let Some(other) = self.instances.get_mut(&id) {
                    other.agent_tab_id = None;
                    other.updated_at = now;
                }
            }
        }
        Ok(new_instance)
    }

    fn renumber(&mut self, instance_id: &str) {
        let Some(order) = self.tab_order.get(instance_id) else {
            return;
        };
        for (position, tab_id) in order.iter().enumerate() {
            if let Some(tab) = self.tabs.get_mut(tab_id) {
                tab.position = u32::try_from(position).unwrap_or(u32::MAX);
            }
        }
    }

    fn repair_selection(&mut self, instance_id: &str) {
        let first = self
            .tab_order
            .get(instance_id)
            .and_then(|order| order.first())
            .cloned();
        let valid: Option<String> = self
            .instances
            .get(instance_id)
            .and_then(|instance| instance.selected_tab_id.clone())
            .filter(|selected| {
                self.tabs
                    .get(selected)
                    .is_some_and(|tab| tab.instance_id == instance_id)
            });
        let agent_valid: Option<String> = self
            .instances
            .get(instance_id)
            .and_then(|instance| instance.agent_tab_id.clone())
            .filter(|agent| {
                self.tabs
                    .get(agent)
                    .is_some_and(|tab| tab.instance_id == instance_id)
            });
        if let Some(instance) = self.instances.get_mut(instance_id) {
            instance.selected_tab_id = valid.or(first);
            instance.agent_tab_id = if instance.owner.is_personal() {
                None
            } else {
                agent_valid
            };
        }
    }
}
