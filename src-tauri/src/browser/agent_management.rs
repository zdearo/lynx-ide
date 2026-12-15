//! Browser and tab management for an agent. A worker session gets browsers of its own, with a
//! profile only it uses, and an orchestrator may share one of its tabs with a real member of the
//! same worktree. Nothing here trusts an id from the arguments or a selected tab by itself: the
//! caller's owner, the tab's owner, per-tab ownership and the live team are checked on every call.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use lynx_browser_protocol::message::PageId;
use lynx_core::agents::agent_tool_definitions::Tool;

use crate::team::team_model::TeamMember;

use super::super::agent_permissions::{Refusal, site_allowed};
use super::super::browser_error::BrowserError;
use super::super::browser_registry::{
    BrowserInstanceInfo, BrowserTabInfo, display_title, normalize_title,
};
use super::super::page_control::Holder;
use super::super::page_owner::PageOwner;
use super::super::web_address::normalize;
use super::*;

impl AgentBrowser {
    /// Runs one browser/tab management tool. It never guesses a page from a tab id, and it refuses
    /// a personal page before looking at anything else.
    pub(super) fn manage(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        tool: Tool,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        if owner.is_personal() {
            return Err(BrowserError::PersonalPagePrivate.into());
        }
        // Management works only for a session that really belongs to the owner's worktree, so a
        // page handed in from elsewhere cannot create, list or close another team's browsers.
        if matches!(owner, PageOwner::Workspace { .. })
            && self.caller_member(caller, owner).is_none()
        {
            return Err(ToolFailure::Failed(
                "this session is not a member of that worktree's team".to_owned(),
            ));
        }
        match tool {
            Tool::List => self.list_browsers(caller, owner),
            Tool::Create => self.create_browser(caller, owner, arguments),
            Tool::Close => self.close_browser(caller, owner, arguments),
            Tool::TabList => self.list_tabs(caller, owner, arguments),
            Tool::TabCreate => self.create_tab(caller, owner, arguments),
            Tool::TabClose => self.close_tab(caller, owner, arguments),
            Tool::TabSelect => self.select_tab(caller, owner, arguments),
            Tool::TabDuplicate => self.duplicate_tab(caller, owner, arguments),
            Tool::TabShare => self.share_tab(caller, owner, arguments),
            Tool::TabRevoke => self.revoke_tab(caller, owner, arguments),
            _ => Err(ToolFailure::UnknownTool(tool.name().to_owned())),
        }
    }

    /// The page a page tool acts on: an explicit tab id when one is given, otherwise this session's
    /// selected tab. Selection is only a pointer; ownership or a live share is checked every time.
    pub(super) fn resolve_tab(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        arguments: &Value,
    ) -> Result<PageId, ToolFailure> {
        if owner.is_personal() {
            return Err(BrowserError::PersonalPagePrivate.into());
        }
        if let Some(tab_id) = arguments.get("tabId").and_then(Value::as_str) {
            return self.explicit_tab_page(caller, owner, tab_id);
        }
        match owner {
            PageOwner::Bot { .. } => Ok(self.service.page_for(owner)?),
            PageOwner::Workspace { .. } => self.own_session_page(caller, owner),
            PageOwner::Personal => Err(BrowserError::PersonalPagePrivate.into()),
        }
    }

    /// Checks, without hydrating or creating anything, that this session may still act on a live
    /// workspace page. Called under the page's turn, it revalidates ownership or a current share
    /// and never trusts a tab selection.
    pub(super) fn revalidate_tab(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        page: PageId,
    ) -> Result<(), ToolFailure> {
        if owner.is_personal() {
            return Err(BrowserError::PersonalPagePrivate.into());
        }
        if self.service.owner_of(page).as_ref() != Some(owner) {
            return Err(ToolFailure::Failed(
                "this page is no longer available to this session".to_owned(),
            ));
        }
        match owner {
            PageOwner::Personal => Err(BrowserError::PersonalPagePrivate.into()),
            PageOwner::Bot { .. } => Ok(()),
            PageOwner::Workspace { .. } => {
                let Some(tab_id) = self.service.tab_id_of_page(page) else {
                    // A legacy page without a logical tab is usable only when explicitly assigned.
                    if self.service.agent_page_of(owner) == Some(page) {
                        return Ok(());
                    }
                    return Err(ToolFailure::Failed(
                        "this page has no tab this session may use".to_owned(),
                    ));
                };
                let (tab, instance) = self.tab_and_instance(&tab_id)?;
                if &instance.owner != owner {
                    return Err(ToolFailure::Failed(
                        "that tab belongs to another owner".to_owned(),
                    ));
                }
                if self.tab_may_use(caller, owner, &tab, &instance) {
                    Ok(())
                } else {
                    Err(ToolFailure::Failed(
                        "this session no longer has access to that tab".to_owned(),
                    ))
                }
            }
        }
    }

    fn explicit_tab_page(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        tab_id: &str,
    ) -> Result<PageId, ToolFailure> {
        let (tab, instance) = self.tab_and_instance(tab_id)?;
        if &instance.owner != owner {
            return Err(ToolFailure::BadArguments(
                "that tab belongs to another owner".to_owned(),
            ));
        }
        if !self.tab_may_use(caller, owner, &tab, &instance) {
            return Err(ToolFailure::BadArguments(
                "this session has no access to that tab".to_owned(),
            ));
        }
        self.ensure_live_page(&tab.id)
    }

    /// The session's selected tab when it is still authorized, otherwise an explicitly assigned
    /// agent tab, then one of the session's own tabs, creating a browser when none exists. An
    /// explicit selection is never diverted to the owner's global agent tab.
    fn own_session_page(&self, caller: &Caller, owner: &PageOwner) -> Result<PageId, ToolFailure> {
        let session = &caller.session;
        if let Some(selected) = self.service.session_tab(session) {
            if let Ok((tab, instance)) = self.tab_and_instance(&selected) {
                if &instance.owner == owner && self.tab_may_use(caller, owner, &tab, &instance) {
                    return self.ensure_live_page(&tab.id);
                }
            }
            self.service.unbind_session_tab(session, &selected);
        }
        if let Some(tab_id) = self.assigned_agent_tab(owner)? {
            return self.ensure_live_page(&tab_id);
        }
        for instance in self.service.instance_list() {
            if &instance.owner != owner
                || !self.service.session_owns_instance(session, &instance.id)
            {
                continue;
            }
            for tab in &instance.tabs {
                if self.service.tab_owned_by(&tab.id, session) {
                    self.service.bind_session_tab(session, &tab.id);
                    return self.ensure_live_page(&tab.id);
                }
            }
        }
        self.create_session_browser(caller, owner)
    }

    fn list_browsers(&self, caller: &Caller, owner: &PageOwner) -> Result<ToolOutput, ToolFailure> {
        let member = self.caller_member(caller, owner);
        let mut browsers = Vec::new();
        for instance in self.service.instance_list() {
            if &instance.owner != owner {
                continue;
            }
            let owned_browser = self
                .service
                .session_owns_instance(&caller.session, &instance.id);
            let mut tabs = Vec::new();
            for tab in &instance.tabs {
                let agent_tab = instance.agent_tab_id.as_deref() == Some(tab.id.as_str());
                let granted = member.as_ref().is_some_and(|member| {
                    self.service
                        .tab_granted_to_session(&tab.id, &member.id, &caller.session)
                });
                let owned = self.service.tab_owned_by(&tab.id, &caller.session);
                if !owned && !granted && !agent_tab {
                    continue;
                }
                tabs.push(self.tab_view(tab, agent_tab, granted, owned));
            }
            if owned_browser || !tabs.is_empty() {
                browsers.push(json!({
                    "instanceId": instance.id,
                    "title": display_title(&instance.title),
                    "owned": owned_browser,
                    "tabs": tabs,
                }));
            }
        }
        Ok(ToolOutput::text(
            json!({ "browsers": browsers }).to_string(),
        ))
    }

    fn create_browser(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        let title = match arguments.get("title").and_then(Value::as_str) {
            Some(raw) => Some(normalize_title(raw)?),
            None => None,
        };
        let url = match arguments.get("url").and_then(Value::as_str) {
            Some(raw) => Some(self.allowed_url(raw)?),
            None => None,
        };
        let profile = session_profile_id(&caller.session);
        let instance = self
            .service
            .create_instance(owner.clone(), title, Some(profile), url)?;
        let Some(tab_id) = instance.tabs.first().map(|tab| tab.id.clone()) else {
            let _ = self.service.delete_instance(&instance.id);
            return Err(ToolFailure::Failed("the browser has no tab".to_owned()));
        };
        // Opening can fail (for example the engine is missing): roll the browser back so no
        // orphan is left and the session keeps its previous selection.
        let state = match self.service.open_tab(&tab_id, false) {
            Ok(state) => state,
            Err(error) => {
                let _ = self.service.delete_instance(&instance.id);
                return Err(error.into());
            }
        };
        if state.page.is_none() {
            let _ = self.service.delete_instance(&instance.id);
            return Err(BrowserError::NotRunning.into());
        }
        self.service
            .bind_session_instance(&caller.session, &instance.id);
        self.service.bind_tab_owner(&tab_id, &caller.session);
        self.service.bind_session_tab(&caller.session, &tab_id);
        Ok(ToolOutput::text(
            json!({
                "instanceId": instance.id,
                "tabId": tab_id,
                "page": state.page,
            })
            .to_string(),
        ))
    }

    fn close_browser(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        let instance_id = string_argument(arguments, "instanceId")?;
        self.service
            .close_agent_instance(&caller.session, owner, &instance_id)?;
        self.service
            .unbind_session_instance(&caller.session, &instance_id);
        Ok(ToolOutput::text(format!("Closed browser {instance_id}.")))
    }

    fn list_tabs(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        let instance_id = string_argument(arguments, "instanceId")?;
        let instance = self.service.instance_get(&instance_id)?;
        if &instance.owner != owner {
            return Err(ToolFailure::BadArguments(
                "that browser belongs to another owner".to_owned(),
            ));
        }
        let member = self.caller_member(caller, owner);
        let owned_browser = self
            .service
            .session_owns_instance(&caller.session, &instance.id);
        let mut tabs = Vec::new();
        for tab in &instance.tabs {
            let agent_tab = instance.agent_tab_id.as_deref() == Some(tab.id.as_str());
            let granted = member.as_ref().is_some_and(|member| {
                self.service
                    .tab_granted_to_session(&tab.id, &member.id, &caller.session)
            });
            let owned = self.service.tab_owned_by(&tab.id, &caller.session);
            if !owned && !granted && !agent_tab {
                continue;
            }
            tabs.push(self.tab_view(tab, agent_tab, granted, owned));
        }
        if !owned_browser && tabs.is_empty() {
            return Err(ToolFailure::Failed(
                "this session has no access to that browser".to_owned(),
            ));
        }
        Ok(ToolOutput::text(
            json!({
                "instanceId": instance.id,
                "owned": owned_browser,
                "tabs": tabs,
            })
            .to_string(),
        ))
    }

    fn create_tab(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        let instance_id = string_argument(arguments, "instanceId")?;
        self.own_instance(caller, owner, &instance_id)?;
        let url = match arguments.get("url").and_then(Value::as_str) {
            Some(raw) => Some(self.allowed_url(raw)?),
            None => None,
        };
        let tab = self.service.create_tab(&instance_id, url, false)?;
        self.service.bind_tab_owner(&tab.id, &caller.session);
        Ok(ToolOutput::text(
            json!({
                "tabId": tab.id,
                "instanceId": tab.instance_id,
                "title": display_title(&tab.title),
                "url": tab.url,
            })
            .to_string(),
        ))
    }

    fn close_tab(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        let tab_id = string_argument(arguments, "tabId")?;
        self.service
            .close_agent_tab(&caller.session, owner, &tab_id)?;
        self.service.unbind_session_tab(&caller.session, &tab_id);
        Ok(ToolOutput::text(format!("Closed tab {tab_id}.")))
    }

    fn select_tab(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        let tab_id = string_argument(arguments, "tabId")?;
        let (tab, instance) = self.tab_and_instance(&tab_id)?;
        if &instance.owner != owner {
            return Err(ToolFailure::BadArguments(
                "that tab belongs to another owner".to_owned(),
            ));
        }
        if !self.tab_may_use(caller, owner, &tab, &instance) {
            return Err(ToolFailure::BadArguments(
                "this session has no access to that tab".to_owned(),
            ));
        }
        self.check_rehydrate_allowed(&tab.id)?;
        let state = self.service.open_tab(&tab.id, false)?;
        self.service.bind_session_tab(&caller.session, &tab.id);
        Ok(ToolOutput::text(
            json!({
                "tabId": tab.id,
                "instanceId": instance.id,
                "page": state.page,
            })
            .to_string(),
        ))
    }

    fn duplicate_tab(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        let tab_id = string_argument(arguments, "tabId")?;
        let (tab, _) = self.own_tab(caller, owner, &tab_id)?;
        if self.tab_is_private(&tab.id) {
            return Err(ToolFailure::Failed(
                "the person is using that tab; it cannot be duplicated".to_owned(),
            ));
        }
        let copy = self.service.duplicate_tab(&tab.id)?;
        self.service.bind_tab_owner(&copy.id, &caller.session);
        Ok(ToolOutput::text(
            json!({
                "tabId": copy.id,
                "instanceId": copy.instance_id,
                "title": display_title(&copy.title),
                "url": copy.url,
            })
            .to_string(),
        ))
    }

    fn share_tab(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        let tab_id = string_argument(arguments, "tabId")?;
        let member_id = string_argument(arguments, "memberId")?;
        let orchestrator = self.orchestrator(caller, owner)?;
        self.own_tab(caller, owner, &tab_id)?;
        let target = self.real_teammate(owner, &member_id)?;
        if target.id == orchestrator.id {
            return Err(ToolFailure::BadArguments(
                "you already use that tab".to_owned(),
            ));
        }
        self.service.grant_tab_access(&tab_id, &target.id);
        Ok(ToolOutput::text(format!(
            "Shared tab {tab_id} with {}.",
            target.id
        )))
    }

    fn revoke_tab(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        let tab_id = string_argument(arguments, "tabId")?;
        let member_id = string_argument(arguments, "memberId")?;
        self.orchestrator(caller, owner)?;
        self.own_tab(caller, owner, &tab_id)?;
        let target = self.real_teammate(owner, &member_id)?;
        self.service.revoke_tab_access(&tab_id, &target.id);
        Ok(ToolOutput::text(format!(
            "Revoked the share of tab {tab_id} from {}.",
            target.id
        )))
    }

    /// The tab the person assigned to this owner's agent, if one is still live enough to open.
    fn assigned_agent_tab(&self, owner: &PageOwner) -> Result<Option<String>, ToolFailure> {
        for instance in self.service.instance_list() {
            if &instance.owner != owner {
                continue;
            }
            let Some(tab_id) = instance.agent_tab_id else {
                continue;
            };
            if let Ok(tab) = self.service.tab_get(&tab_id) {
                if tab.instance_id == instance.id {
                    return Ok(Some(tab_id));
                }
            }
        }
        Ok(None)
    }

    fn ensure_live_page(&self, tab_id: &str) -> Result<PageId, ToolFailure> {
        let state = self.service.tab_state(tab_id)?;
        if let Some(page) = state.page {
            return Ok(page);
        }
        self.check_rehydrate_allowed(tab_id)?;
        let state = self.service.open_tab(tab_id, false)?;
        state
            .page
            .ok_or_else(|| ToolFailure::from(BrowserError::NotRunning))
    }

    /// Refuses to rehydrate a persisted tab whose address is outside the allowed sites, before
    /// touching the registry or the engine. A tab with a live page is already past this point.
    fn check_rehydrate_allowed(&self, tab_id: &str) -> Result<(), ToolFailure> {
        let state = self.service.tab_state(tab_id)?;
        if state.page.is_some() {
            return Ok(());
        }
        let tab = self.service.tab_get(tab_id)?;
        let url = tab.url.trim();
        if url.is_empty() || url == "about:blank" {
            return Ok(());
        }
        let normalized = normalize(url)?;
        if !site_allowed(&self.policy.allowed_sites(), &normalized) {
            return Err(self.site_refusal(&normalized));
        }
        Ok(())
    }

    fn allowed_url(&self, input: &str) -> Result<String, ToolFailure> {
        let url = normalize(input)?;
        if !site_allowed(&self.policy.allowed_sites(), &url) {
            return Err(self.site_refusal(&url));
        }
        Ok(url)
    }

    /// The refusal names only the host of the address, never the full URL the agent passed.
    fn site_refusal(&self, url: &str) -> ToolFailure {
        let host = Url::parse(url)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_owned))
            .unwrap_or_else(|| "that site".to_owned());
        Refusal::SiteNotAllowed(host).into()
    }

    fn tab_and_instance(
        &self,
        tab_id: &str,
    ) -> Result<(BrowserTabInfo, BrowserInstanceInfo), ToolFailure> {
        let tab = self.service.tab_get(tab_id)?;
        let instance = self.service.instance_get(&tab.instance_id)?;
        Ok((tab, instance))
    }

    /// Whether this session may act on a tab: an explicitly assigned agent tab, a tab it created,
    /// or a tab with a current share to this session's live member. Selection is never enough.
    fn tab_may_use(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        tab: &BrowserTabInfo,
        instance: &BrowserInstanceInfo,
    ) -> bool {
        if instance.agent_tab_id.as_deref() == Some(tab.id.as_str()) {
            return true;
        }
        if self.service.tab_owned_by(&tab.id, &caller.session) {
            return true;
        }
        self.member_has_grant(caller, owner, &tab.id)
    }

    fn member_has_grant(&self, caller: &Caller, owner: &PageOwner, tab_id: &str) -> bool {
        match self.caller_member(caller, owner) {
            Some(member) => {
                self.service
                    .tab_granted_to_session(tab_id, &member.id, &caller.session)
            }
            None => false,
        }
    }

    /// Whether the live page of a tab is held or marked private by the person, so its address and
    /// title must not be shown to an agent.
    fn tab_is_private(&self, tab_id: &str) -> bool {
        match self.service.tab_state(tab_id) {
            Ok(state) => matches!(state.holder, Some(Holder::Person)) || !state.agent_reads_page,
            Err(_) => false,
        }
    }

    fn tab_view(&self, tab: &BrowserTabInfo, agent_tab: bool, granted: bool, owned: bool) -> Value {
        let private = self.tab_is_private(&tab.id);
        json!({
            "tabId": tab.id,
            "instanceId": tab.instance_id,
            "title": if private { String::new() } else { display_title(&tab.title) },
            "url": if private { String::new() } else { tab.url.clone() },
            "selected": tab.selected,
            "agentTab": agent_tab,
            "granted": granted,
            "owned": owned,
        })
    }

    /// The caller as a real member of the owner's worktree, from the live team in the database.
    fn caller_member(&self, caller: &Caller, owner: &PageOwner) -> Option<TeamMember> {
        let member = self.service.team_member_for_session(&caller.session)?;
        let PageOwner::Workspace { worktree_path } = owner else {
            return None;
        };
        self.service
            .same_worktree(&member.worktree, worktree_path)
            .then_some(member)
    }

    fn orchestrator(&self, caller: &Caller, owner: &PageOwner) -> Result<TeamMember, ToolFailure> {
        let member = self.caller_member(caller, owner).ok_or_else(|| {
            ToolFailure::Failed(
                "only a member of this worktree's team may share browser tabs".to_owned(),
            )
        })?;
        if !member.orchestrator {
            return Err(ToolFailure::Failed(
                "only the team's orchestrator may share browser tabs".to_owned(),
            ));
        }
        Ok(member)
    }

    /// A real member of the owner's worktree, never the caller and never an id from outside it.
    fn real_teammate(&self, owner: &PageOwner, member_id: &str) -> Result<TeamMember, ToolFailure> {
        let PageOwner::Workspace { worktree_path } = owner else {
            return Err(ToolFailure::Failed(
                "only a worktree's team can share browser tabs".to_owned(),
            ));
        };
        let member = self
            .service
            .team_member(member_id)
            .ok_or_else(|| ToolFailure::BadArguments("that member does not exist".to_owned()))?;
        if !self.service.same_worktree(&member.worktree, worktree_path) {
            return Err(ToolFailure::Failed(
                "that member is not in this worktree's team".to_owned(),
            ));
        }
        Ok(member)
    }

    /// A browser this session created. Closing or changing another member's browser, or the
    /// person's own, is refused.
    fn own_instance(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        instance_id: &str,
    ) -> Result<BrowserInstanceInfo, ToolFailure> {
        let instance = self.service.instance_get(instance_id)?;
        if &instance.owner != owner {
            return Err(ToolFailure::BadArguments(
                "that browser belongs to another owner".to_owned(),
            ));
        }
        if !self
            .service
            .session_owns_instance(&caller.session, instance_id)
        {
            return Err(ToolFailure::Failed(
                "this session can only change the browser it created".to_owned(),
            ));
        }
        Ok(instance)
    }

    /// A tab this session created, even when another browser of the same session is selected. A
    /// tab a person added to one of its browsers is not owned and is refused.
    fn own_tab(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        tab_id: &str,
    ) -> Result<(BrowserTabInfo, BrowserInstanceInfo), ToolFailure> {
        let (tab, instance) = self.tab_and_instance(tab_id)?;
        if &instance.owner != owner {
            return Err(ToolFailure::BadArguments(
                "that tab belongs to another owner".to_owned(),
            ));
        }
        if !self.service.tab_owned_by(&tab.id, &caller.session) {
            return Err(ToolFailure::Failed(
                "this session can only change tabs it created".to_owned(),
            ));
        }
        Ok((tab, instance))
    }

    fn create_session_browser(
        &self,
        caller: &Caller,
        owner: &PageOwner,
    ) -> Result<PageId, ToolFailure> {
        let profile = session_profile_id(&caller.session);
        let instance = self
            .service
            .create_instance(owner.clone(), None, Some(profile), None)?;
        let Some(tab_id) = instance.tabs.first().map(|tab| tab.id.clone()) else {
            let _ = self.service.delete_instance(&instance.id);
            return Err(ToolFailure::Failed("the browser has no tab".to_owned()));
        };
        // Opening can fail (for example the engine is missing): roll the browser back so no
        // orphan is left.
        let state = match self.service.open_tab(&tab_id, false) {
            Ok(state) => state,
            Err(error) => {
                let _ = self.service.delete_instance(&instance.id);
                return Err(error.into());
            }
        };
        let Some(page) = state.page else {
            let _ = self.service.delete_instance(&instance.id);
            return Err(BrowserError::NotRunning.into());
        };
        self.service
            .bind_session_instance(&caller.session, &instance.id);
        self.service.bind_tab_owner(&tab_id, &caller.session);
        self.service.bind_session_tab(&caller.session, &tab_id);
        Ok(page)
    }
}

fn string_argument(arguments: &Value, key: &str) -> Result<String, ToolFailure> {
    let text = arguments.get(key).and_then(Value::as_str).unwrap_or("");
    if text.is_empty() {
        return Err(ToolFailure::BadArguments(format!("{key} is required")));
    }
    Ok(text.to_owned())
}

/// The profile id of a session's own browser: a fixed, opaque name that no other session shares, so
/// the engine keeps its storage apart. It follows the profile-id rules (lowercase hex and a dash).
fn session_profile_id(session: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"lynx-browser-session-profile-v1\0");
    hash.update(session.as_bytes());
    let digest = hash.finalize();
    let hex: String = digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("session-{hex}")
}
