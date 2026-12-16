//! Tool bridge for the `emulator_*` CLI tools. The caller is always the authenticated terminal
//! session; ownership, live Team grants, device scope and session state are rechecked under a
//! per-session lock before any operation runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use lynx_core::agents::emulator_tools as tools;
use serde_json::{Value, json};
use tauri::{AppHandle, Runtime};
use tauri_specta::Event;

use crate::agents::hook_hub::ToolHandler;
use crate::bots::conversation_key::SessionKey;
use crate::browser::{PageOwner, SessionOwners};
use crate::emulator::commands::{
    EmulatorDevicesChanged, EmulatorLinksChanged, EmulatorSessionChanged, EmulatorSessionRemoved,
};
use crate::emulator::error::EmulatorError;
use crate::emulator::service::{EmulatorService, EmulatorSessionOrigin};
use crate::emulator::types::{
    EmulatorButton, EmulatorInput, EmulatorSession, EmulatorSessionState,
};
use crate::files::path_inside_worktree::resolve_inside;
use crate::team::team_model::{TeamMember, TeamMemberKind};
use crate::team::team_service::TeamService;

mod automation;

#[derive(Clone)]
struct SessionGrant {
    session_id: String,
    member_id: String,
    member_session_id: String,
}

struct CallerContext {
    session: String,
    worktree: String,
    canonical_worktree: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionAction {
    Use,
    Close,
    Share,
    Revoke,
}

struct AuthorizedSession {
    origin: EmulatorSessionOrigin,
    owned: bool,
}

enum Reply {
    Text(String),
    Image { text: String, png: Vec<u8> },
}

pub struct EmulatorToolBridge<R: Runtime> {
    service: Arc<EmulatorService>,
    owners: SessionOwners,
    team: Arc<TeamService>,
    app: AppHandle<R>,
    gates: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    grants: Mutex<Vec<SessionGrant>>,
}

impl<R: Runtime> EmulatorToolBridge<R> {
    pub fn new(
        service: Arc<EmulatorService>,
        owners: SessionOwners,
        team: Arc<TeamService>,
        app: AppHandle<R>,
    ) -> Self {
        Self {
            service,
            owners,
            team,
            app,
            gates: Mutex::new(HashMap::new()),
            grants: Mutex::new(Vec::new()),
        }
    }

    fn gate(&self, key: &str) -> Arc<Mutex<()>> {
        let mut gates = self.gates.lock().unwrap_or_else(PoisonError::into_inner);
        gates
            .entry(key.to_owned())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    fn session_gate(&self, session_id: &str) -> Arc<Mutex<()>> {
        self.gate(&format!("session:{session_id}"))
    }

    fn grants(&self) -> MutexGuard<'_, Vec<SessionGrant>> {
        self.grants.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn caller_context(&self, session_id: &str) -> Result<CallerContext, String> {
        if session_id.starts_with("bot:")
            || session_id.starts_with("channel:")
            || session_id.parse::<SessionKey>().is_ok()
        {
            return Err(
                "Android emulator tools are available only to agents running in a worktree terminal; bots and channels cannot use them."
                    .to_owned(),
            );
        }
        let owner = self.owners.get(session_id).ok_or_else(|| {
            "this agent's session has no emulator owner; start the agent from a Lynx terminal"
                .to_owned()
        })?;
        match owner {
            PageOwner::Personal => {
                Err("Personal sessions cannot use the Android emulator".to_owned())
            }
            PageOwner::Bot { .. } => Err(
                "Android emulator tools are not available to bots; use a worktree agent terminal"
                    .to_owned(),
            ),
            PageOwner::Workspace { worktree_path } => {
                if worktree_path.starts_with("lynx-ssh:") {
                    return Err(
                        "Android emulator tools are available only on the computer running the worktree; remote SSH terminals are not supported"
                            .to_owned(),
                    );
                }
                let canonical = std::fs::canonicalize(&worktree_path).map_err(|_| {
                    format!("the worktree folder {worktree_path} is not available on this computer")
                })?;
                if !canonical.is_dir() {
                    return Err(format!(
                        "the worktree folder {worktree_path} is not a directory"
                    ));
                }
                Ok(CallerContext {
                    session: session_id.to_owned(),
                    worktree: worktree_path,
                    canonical_worktree: canonical,
                })
            }
        }
    }

    fn member_for_session(
        &self,
        session: &str,
        worktree: &str,
    ) -> Result<Option<TeamMember>, String> {
        let members = self
            .team
            .members()
            .map_err(|error| format!("could not read the Team: {error}"))?;
        Ok(members.into_iter().find(|member| {
            member.kind == TeamMemberKind::Agent
                && member.harness.is_some()
                && member.session_id.as_deref() == Some(session)
                && same_worktree(&member.worktree, worktree)
        }))
    }

    fn no_access_message(&self, origin: &EmulatorSessionOrigin) -> String {
        if origin.owner_session.is_none() {
            format!(
                "emulator session {} is not connected to this agent on the canvas; connect this agent to the device on the canvas to allow it",
                origin.session.id
            )
        } else {
            format!(
                "this session does not have access to emulator session {}; connect this agent to the device on the canvas or ask its Team for a share",
                origin.session.id
            )
        }
    }

    /// Rechecks the worktree, ownership or live share and the current Team before an operation.
    fn authorize_session(
        &self,
        caller: &CallerContext,
        session_id: &str,
        action: SessionAction,
    ) -> Result<AuthorizedSession, String> {
        let origin = self
            .service
            .session_origin(session_id)
            .map_err(|error| match error {
                EmulatorError::SessionNotFound(_) => format!(
                    "emulator session {session_id} was not found; call emulator_list and try again"
                ),
                other => other.to_string(),
            })?;
        if !same_worktree(&origin.session.worktree_path, &caller.worktree) {
            return Err("that emulator session belongs to another worktree".to_owned());
        }
        // A session reattached to an AVD that now belongs to someone else (or to an external
        // device) loses managed. The owning session and manual links are judged below.
        let owned = origin.owner_session.as_deref() == Some(caller.session.as_str());
        if owned {
            if !origin.session.managed {
                return Err(format!(
                    "emulator session {} is not managed by Lynx for this worktree; start an AVD from this session or connect this agent to the device on the canvas.",
                    origin.session.id
                ));
            }
            return Ok(AuthorizedSession {
                origin,
                owned: true,
            });
        }
        match action {
            SessionAction::Close => {
                return Err(format!(
                    "only the agent session that opened emulator session {session_id} can close it"
                ));
            }
            SessionAction::Share | SessionAction::Revoke => {
                return Err(format!(
                    "only the agent session that opened emulator session {session_id} can share or revoke it"
                ));
            }
            SessionAction::Use => {}
        }
        let Some(member) = self.member_for_session(&caller.session, &caller.worktree)? else {
            return Err(self.no_access_message(&origin));
        };
        if self
            .service
            .link_allows(&origin.session.id, &member.id, &caller.session)
        {
            return Ok(AuthorizedSession {
                origin,
                owned: false,
            });
        }
        if !origin.session.managed {
            return Err(format!(
                "emulator session {} is not managed by Lynx for this worktree; connect this agent to the device on the canvas to allow it.",
                origin.session.id
            ));
        }
        if let Some(owner_session) = origin.owner_session.as_deref() {
            let owner_active = matches!(
                self.owners.get(owner_session),
                Some(PageOwner::Workspace { worktree_path })
                    if same_worktree(&worktree_path, &origin.session.worktree_path)
            );
            if !owner_active {
                return Err(
                    "the agent session that owns this emulator is no longer active; ask its Team for a new share"
                        .to_owned(),
                );
            }
        }
        let granted = {
            let mut grants = self.grants();
            let has = grants.iter().any(|grant| {
                grant.session_id == session_id
                    && grant.member_id == member.id
                    && grant.member_session_id == caller.session
            });
            if !has {
                grants.retain(|grant| {
                    !(grant.session_id == session_id
                        && grant.member_id == member.id
                        && grant.member_session_id != caller.session)
                });
            }
            has
        };
        if !granted {
            return Err(self.no_access_message(&origin));
        }
        Ok(AuthorizedSession {
            origin,
            owned: false,
        })
    }

    fn orchestrator_member(
        &self,
        caller: &CallerContext,
        worktree: &str,
    ) -> Result<TeamMember, String> {
        let member = self
            .member_for_session(&caller.session, worktree)?
            .ok_or_else(|| {
                "only a member of this worktree's team may share emulator sessions".to_owned()
            })?;
        if !member.orchestrator {
            return Err("only the team's orchestrator may share emulator sessions".to_owned());
        }
        Ok(member)
    }

    fn real_teammate(&self, worktree: &str, member_id: &str) -> Result<TeamMember, String> {
        let members = self
            .team
            .members()
            .map_err(|error| format!("could not read the Team: {error}"))?;
        let member = members
            .into_iter()
            .find(|member| member.id == member_id)
            .ok_or_else(|| "that member does not exist".to_owned())?;
        if !same_worktree(&member.worktree, worktree) {
            return Err("that member is not in this worktree's team".to_owned());
        }
        Ok(member)
    }

    fn default_session_id(&self, caller: &CallerContext) -> Result<String, String> {
        let mut owned = Vec::new();
        for session in self.service.sessions(None) {
            let Ok(origin) = self.service.session_origin(&session.id) else {
                continue;
            };
            if origin.owner_session.as_deref() == Some(caller.session.as_str())
                && same_worktree(&origin.session.worktree_path, &caller.worktree)
            {
                owned.push(origin);
            }
        }
        if let Some(origin) = owned
            .iter()
            .find(|origin| is_usable_state(origin.session.state))
            .or_else(|| owned.first())
        {
            return Ok(origin.session.id.clone());
        }
        let mut accessible = Vec::new();
        for session in self.service.sessions(None) {
            let Ok(origin) = self.service.session_origin(&session.id) else {
                continue;
            };
            if !same_worktree(&origin.session.worktree_path, &caller.worktree) {
                continue;
            }
            if origin.owner_session.as_deref() == Some(caller.session.as_str()) {
                continue;
            }
            if self
                .authorize_session(caller, &origin.session.id, SessionAction::Use)
                .is_ok()
            {
                accessible.push(origin.session.id);
            }
        }
        match accessible.len() {
            0 => Err(
                "no emulator session for this worktree; call emulator_open first, connect this agent to a device on the canvas, or pass a sessionId from emulator_list"
                    .to_owned(),
            ),
            1 => Ok(accessible.remove(0)),
            _ => Err(
                "more than one emulator session is available; pass a sessionId from emulator_list"
                    .to_owned(),
            ),
        }
    }

    fn with_action<T>(
        &self,
        caller_session: &str,
        session_id: Option<&str>,
        action: SessionAction,
        require_usable: bool,
        run: impl FnOnce(&CallerContext, &AuthorizedSession) -> Result<T, String>,
    ) -> Result<T, String> {
        let caller = self.caller_context(caller_session)?;
        let resolved_id = match session_id.map(str::trim).filter(|id| !id.is_empty()) {
            Some(id) => id.to_owned(),
            None => self.default_session_id(&caller)?,
        };
        let gate = self.session_gate(&resolved_id);
        let _guard = gate.lock().unwrap_or_else(PoisonError::into_inner);
        // The authenticated owner and the session access are rechecked under the lock, in the
        // same step as the operation, so a revoked share or a closed session cannot race it.
        let fresh = self.caller_context(caller_session)?;
        if fresh.canonical_worktree != caller.canonical_worktree {
            return Err("this agent's worktree changed during the call".to_owned());
        }
        let authorized = self.authorize_session(&fresh, &resolved_id, action)?;
        if require_usable {
            ensure_usable(&authorized.origin.session)?;
        }
        run(&fresh, &authorized)
    }

    fn list(&self, caller_session: &str, _arguments: &Value) -> Result<Reply, String> {
        let caller = self.caller_context(caller_session)?;
        let raw_devices = self
            .service
            .list_devices(Some(&caller.worktree))
            .map_err(emulator_error)?;
        let mut devices = Vec::new();
        for device in raw_devices {
            // Agents only see free AVDs they can start themselves. Running emulators, physical
            // devices and anything attached to the canvas for manual use stay hidden.
            if matches!(
                device.state,
                crate::emulator::types::EmulatorDeviceState::Shutdown
            ) && device.detail.as_deref() == Some("avd")
            {
                devices.push(device_json(&device, "avd"));
            }
        }
        let mut sessions = Vec::new();
        for session in self.service.sessions(None) {
            let gate = self.session_gate(&session.id);
            let _guard = gate.lock().unwrap_or_else(PoisonError::into_inner);
            let fresh = self.caller_context(caller_session)?;
            if fresh.canonical_worktree != caller.canonical_worktree {
                continue;
            }
            if let Ok(authorized) = self.authorize_session(&fresh, &session.id, SessionAction::Use)
            {
                sessions.push(session_json(&authorized.origin, authorized.owned));
            }
        }
        let payload = json!({
            "worktree": caller.worktree,
            "sessions": sessions,
            "devices": devices,
        });
        Ok(Reply::Text(payload.to_string()))
    }

    fn open(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let caller = self.caller_context(caller_session)?;
        let requested = optional_string(arguments, "deviceId")?;
        let mut own = Vec::new();
        for session in self.service.sessions(None) {
            let Ok(origin) = self.service.session_origin(&session.id) else {
                continue;
            };
            if origin.owner_session.as_deref() == Some(caller.session.as_str())
                && same_worktree(&origin.session.worktree_path, &caller.worktree)
                && requested.as_deref().is_none_or(|target| {
                    origin.session.device_id == target || origin.avd_name.as_deref() == Some(target)
                })
            {
                own.push(origin);
            }
        }
        if let Some(origin) = own
            .iter()
            .find(|origin| is_usable_state(origin.session.state))
            .or_else(|| own.first())
            .cloned()
        {
            let gate = self.session_gate(&origin.session.id);
            let _guard = gate.lock().unwrap_or_else(PoisonError::into_inner);
            let fresh = self.caller_context(caller_session)?;
            let current = self
                .service
                .session_origin(&origin.session.id)
                .map_err(emulator_error)?;
            if current.owner_session.as_deref() != Some(fresh.session.as_str())
                || !same_worktree(&current.session.worktree_path, &fresh.worktree)
            {
                return Err(
                    "this emulator session is no longer available to this session".to_owned(),
                );
            }
            if !current.session.managed {
                return Err(
                    "this emulator was not started by Lynx for this worktree; agents can only use their own AVD or a device connected to them on the canvas"
                        .to_owned(),
                );
            }
            let session = self
                .service
                .open(
                    &fresh.worktree,
                    Some(&current.session.device_id),
                    Some(&fresh.session),
                    true,
                )
                .map_err(emulator_error)?;
            if !session.managed {
                let _ = self.service.disconnect(&session.id);
                return Err(
                    "this emulator is no longer managed by Lynx for this worktree; agents cannot reopen it without explicit authorization"
                        .to_owned(),
                );
            }
            self.emit_changed(&session);
            self.emit_devices(&fresh.worktree);
            return Ok(Reply::Text(session_payload(&session, true).to_string()));
        }
        let target = match requested {
            Some(target) => {
                self.validate_device_target(&caller, &target)?;
                target
            }
            None => self.pick_default_device(&caller)?,
        };
        let gate = self.gate(&format!("avd:{target}"));
        let _guard = gate.lock().unwrap_or_else(PoisonError::into_inner);
        let fresh = self.caller_context(caller_session)?;
        if fresh.canonical_worktree != caller.canonical_worktree {
            return Err("this agent's worktree changed during the call".to_owned());
        }
        self.validate_device_target(&fresh, &target)?;
        self.ensure_avd_not_in_use(&fresh, &target)?;
        let session = self
            .service
            .open(&fresh.worktree, Some(&target), Some(&fresh.session), true)
            .map_err(emulator_error)?;
        let origin = self
            .service
            .session_origin(&session.id)
            .map_err(emulator_error)?;
        if !session.managed || origin.avd_name.as_deref() != Some(target.as_str()) {
            let _ = self.service.disconnect(&session.id);
            let _ = self.service.close_session(&session.id);
            return Err(
                "that AVD is in use or was started outside this session; choose a free AVD or an explicitly shared session"
                    .to_owned(),
            );
        }
        self.emit_changed(&session);
        self.emit_devices(&fresh.worktree);
        Ok(Reply::Text(session_payload(&session, true).to_string()))
    }

    fn ensure_avd_not_in_use(&self, caller: &CallerContext, target: &str) -> Result<(), String> {
        for session in self.service.sessions(None) {
            let Ok(origin) = self.service.session_origin(&session.id) else {
                continue;
            };
            if origin.avd_name.as_deref() == Some(target)
                && same_worktree(&origin.session.worktree_path, &caller.worktree)
            {
                return Err(format!(
                    "Android Virtual Device {target} is already in use by another session; agents cannot reopen it as a new session; ask for an explicit share with emulator_share or choose a free AVD"
                ));
            }
        }
        for session in self.service.sessions(None) {
            let Ok(origin) = self.service.session_origin(&session.id) else {
                continue;
            };
            if origin.avd_name.as_deref() == Some(target) {
                return Err(format!(
                    "Android Virtual Device {target} is already in use in another worktree; agents cannot reopen it as a new session; choose a free AVD"
                ));
            }
        }
        Ok(())
    }

    fn validate_device_target(&self, caller: &CallerContext, target: &str) -> Result<(), String> {
        let devices = self
            .service
            .list_devices(Some(&caller.worktree))
            .map_err(emulator_error)?;
        let shutdown_avd = devices.iter().any(|device| {
            device.id == target
                && device.detail.as_deref() == Some("avd")
                && matches!(
                    device.state,
                    crate::emulator::types::EmulatorDeviceState::Shutdown
                )
        });
        if shutdown_avd {
            return Ok(());
        }
        if let Some(device) = devices.iter().find(|device| {
            matches!(
                device.state,
                crate::emulator::types::EmulatorDeviceState::Booted
            ) && (device.id == target || device.name == target)
        }) {
            if device.id.starts_with("emulator-") {
                return Err(format!(
                    "Android Virtual Device or emulator {target} is already running; agents cannot reopen an emulator in use by another agent or worktree, or one started outside Lynx; use an explicitly shared session or a free AVD"
                ));
            }
            return Err(format!(
                "device {} is a physical Android device; link it to this agent on the canvas and use its sessionId from emulator_list instead of opening it by name",
                device.id
            ));
        }
        Err(format!(
            "{target} is not a free Android Virtual Device in this worktree; agents may only open a free AVD shown by emulator_list"
        ))
    }

    fn pick_default_device(&self, caller: &CallerContext) -> Result<String, String> {
        let devices = self
            .service
            .list_devices(Some(&caller.worktree))
            .map_err(emulator_error)?;
        if let Some(avd) = devices.iter().find(|device| {
            device.detail.as_deref() == Some("avd")
                && matches!(
                    device.state,
                    crate::emulator::types::EmulatorDeviceState::Shutdown
                )
        }) {
            return Ok(avd.id.clone());
        }
        Err(
            "no free Android Virtual Device is available; physical devices, external emulators and AVDs already in use are not offered to agents; ask the user for a free AVD or an explicitly shared session"
                .to_owned(),
        )
    }

    fn screenshot(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let (session, png) = self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                let id = &authorized.origin.session.id;
                let png = self.service.screenshot_png(id).map_err(emulator_error)?;
                Ok((authorized.origin.session.clone(), png))
            },
        )?;
        let text = format!(
            "Android emulator {} ({}) at {}x{}",
            session.device_name,
            session.device_id,
            session.width.unwrap_or(0),
            session.height.unwrap_or(0)
        );
        Ok(Reply::Image { text, png })
    }

    fn inspect(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let (session, tree) = self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                let session = authorized.origin.session.clone();
                let tree = self
                    .service
                    .accessibility_tree(&session.id)
                    .map_err(emulator_error)?;
                Ok((session, tree))
            },
        )?;
        let payload = json!({
            "sessionId": session.id,
            "deviceId": session.device_id,
            "deviceName": session.device_name,
            "width": session.width,
            "height": session.height,
            "rotation": session.rotation,
            "tree": tree,
        });
        Ok(Reply::Text(payload.to_string()))
    }

    fn tap(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let x = number_argument(arguments, "x")?;
        let y = number_argument(arguments, "y")?;
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                self.service
                    .input(&authorized.origin.session.id, &EmulatorInput::Tap { x, y })
                    .map_err(emulator_error)?;
                Ok(Reply::Text(format!("Tapped at ({x:.3}, {y:.3}).")))
            },
        )
    }

    fn swipe(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let from_x = number_argument(arguments, "fromX")?;
        let from_y = number_argument(arguments, "fromY")?;
        let to_x = number_argument(arguments, "toX")?;
        let to_y = number_argument(arguments, "toY")?;
        let duration_ms = optional_u32(arguments, "durationMs")?;
        if let Some(duration) = duration_ms
            && !(1..=10_000).contains(&duration)
        {
            return Err("durationMs must be between 1 and 10000".to_owned());
        }
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                self.service
                    .input(
                        &authorized.origin.session.id,
                        &EmulatorInput::Swipe {
                            from_x,
                            from_y,
                            to_x,
                            to_y,
                            duration_ms,
                        },
                    )
                    .map_err(emulator_error)?;
                Ok(Reply::Text(format!(
                    "Swiped from ({from_x:.3}, {from_y:.3}) to ({to_x:.3}, {to_y:.3})."
                )))
            },
        )
    }

    fn type_text(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let text = required_text(arguments, "text")?;
        if text.is_empty() {
            return Err("text is required".to_owned());
        }
        let count = text.chars().count();
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                self.service
                    .input(
                        &authorized.origin.session.id,
                        &EmulatorInput::Text { text: text.clone() },
                    )
                    .map_err(emulator_error)?;
                Ok(Reply::Text(format!("Typed {count} characters.")))
            },
        )
    }

    fn key(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let button = arguments.get("button").and_then(Value::as_str);
        let key = arguments.get("key").and_then(Value::as_str);
        if button.is_some() && key.is_some() {
            return Err("pass either key or button, not both".to_owned());
        }
        let (input, label) = if let Some(button) = button {
            let parsed = parse_button(button)?;
            (
                EmulatorInput::Button { button: parsed },
                format!("button {button}"),
            )
        } else {
            let key = key.ok_or_else(|| "key or button is required".to_owned())?;
            if key.trim().is_empty() {
                return Err("key is required".to_owned());
            }
            let code = arguments
                .get("code")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let input = EmulatorInput::Key {
                key: key.to_owned(),
                code,
                shift: optional_bool(arguments, "shift")?,
                control: optional_bool(arguments, "control")?,
                alt: optional_bool(arguments, "alt")?,
                meta: optional_bool(arguments, "meta")?,
            };
            (input, format!("key {key}"))
        };
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                self.service
                    .input(&authorized.origin.session.id, &input)
                    .map_err(emulator_error)?;
                Ok(Reply::Text(format!("Pressed {label}.")))
            },
        )
    }

    fn install(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let relative = required_string(arguments, "path")?;
        let reinstall = optional_bool(arguments, "reinstall")?.unwrap_or(false);
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |caller, authorized| {
                let apk = resolve_apk_path(&caller.canonical_worktree, &relative)?;
                let apk_text = apk
                    .to_str()
                    .ok_or_else(|| "the APK path is not valid UTF-8".to_owned())?;
                self.service
                    .install_apk(&authorized.origin.session.id, apk_text, reinstall)
                    .map_err(emulator_error)?;
                Ok(Reply::Text(format!("Installed {relative}.")))
            },
        )
    }

    fn launch(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let package = required_string(arguments, "package")?;
        let activity = optional_string(arguments, "activity")?;
        let label = package.clone();
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                self.service
                    .launch_app(&authorized.origin.session.id, &package, activity.as_deref())
                    .map_err(emulator_error)?;
                Ok(Reply::Text(format!("Launched {label}.")))
            },
        )
    }

    fn logs(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let lines = optional_u32(arguments, "lines")?;
        if let Some(lines) = lines
            && !(1..=2000).contains(&lines)
        {
            return Err("lines must be between 1 and 2000".to_owned());
        }
        let filters = optional_string_array(arguments, "filters")?;
        if let Some(filters) = &filters
            && filters.len() > 16
        {
            return Err("at most 16 logcat filters are allowed".to_owned());
        }
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                let entries = self
                    .service
                    .logcat(
                        &authorized.origin.session.id,
                        Some(lines.unwrap_or(100)),
                        filters.as_deref(),
                    )
                    .map_err(emulator_error)?;
                let payload = json!({
                    "sessionId": authorized.origin.session.id,
                    "entries": entries,
                });
                Ok(Reply::Text(payload.to_string()))
            },
        )
    }

    fn close(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let (id, result, worktree) = self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Close,
            false,
            |caller, authorized| {
                let id = authorized.origin.session.id.clone();
                let result = self.service.close_session(&id).map_err(emulator_error)?;
                self.grants().retain(|grant| grant.session_id != id);
                Ok((id, result, caller.worktree.clone()))
            },
        )?;
        for removed in &result.removed_sessions {
            self.emit_removed(removed);
        }
        self.emit_devices(&worktree);
        self.emit_links(&worktree);
        let mut text = format!("Closed emulator session {id}.");
        if result.shutdown {
            text.push_str(" Lynx shut down the emulator.");
        }
        if let Some(reason) = result.reason {
            text.push(' ');
            text.push_str(&reason);
            text.push('.');
        }
        Ok(Reply::Text(text))
    }

    fn share(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = required_string(arguments, "sessionId")?;
        let member_id = required_string(arguments, "memberId")?;
        self.with_action(
            caller_session,
            Some(&session_id),
            SessionAction::Share,
            false,
            |caller, authorized| {
                let worktree = authorized.origin.session.worktree_path.clone();
                let orchestrator = self.orchestrator_member(caller, &worktree)?;
                let target = self.real_teammate(&worktree, &member_id)?;
                if target.id == orchestrator.id {
                    return Err("you already use that emulator session".to_owned());
                }
                let target_session = target
                    .session_id
                    .clone()
                    .filter(|session| !session.trim().is_empty())
                    .ok_or_else(|| {
                        "that member has no live agent session to share the emulator with"
                            .to_owned()
                    })?;
                let mut grants = self.grants();
                grants.retain(|grant| {
                    !(grant.session_id == session_id && grant.member_id == target.id)
                });
                grants.push(SessionGrant {
                    session_id: session_id.clone(),
                    member_id: target.id.clone(),
                    member_session_id: target_session,
                });
                Ok(Reply::Text(format!(
                    "Shared emulator session {session_id} with {}.",
                    target.id
                )))
            },
        )
    }

    fn revoke(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = required_string(arguments, "sessionId")?;
        let member_id = required_string(arguments, "memberId")?;
        self.with_action(
            caller_session,
            Some(&session_id),
            SessionAction::Revoke,
            false,
            |caller, authorized| {
                let worktree = authorized.origin.session.worktree_path.clone();
                self.orchestrator_member(caller, &worktree)?;
                let target = self.real_teammate(&worktree, &member_id)?;
                self.grants().retain(|grant| {
                    !(grant.session_id == session_id && grant.member_id == target.id)
                });
                Ok(Reply::Text(format!(
                    "Revoked the share of emulator session {session_id} from {}.",
                    target.id
                )))
            },
        )
    }

    fn emit_changed(&self, session: &EmulatorSession) {
        let _ = EmulatorSessionChanged {
            session: session.clone(),
        }
        .emit(&self.app);
    }

    fn emit_removed(&self, session_id: &str) {
        let _ = EmulatorSessionRemoved {
            session_id: session_id.to_owned(),
        }
        .emit(&self.app);
    }

    fn emit_devices(&self, worktree_path: &str) {
        let _ = EmulatorDevicesChanged {
            worktree_path: worktree_path.to_owned(),
        }
        .emit(&self.app);
    }

    fn emit_links(&self, worktree_path: &str) {
        let _ = EmulatorLinksChanged {
            worktree_path: worktree_path.to_owned(),
        }
        .emit(&self.app);
    }
}

impl<R: Runtime> ToolHandler for EmulatorToolBridge<R> {
    fn call(&self, session_id: &str, _agent: &str, tool: &str, arguments: Value) -> Value {
        let outcome = match tool {
            tools::LIST => self.list(session_id, &arguments),
            tools::OPEN => self.open(session_id, &arguments),
            tools::SCREENSHOT => self.screenshot(session_id, &arguments),
            tools::INSPECT => self.inspect(session_id, &arguments),
            tools::TAP => self.tap(session_id, &arguments),
            tools::SWIPE => self.swipe(session_id, &arguments),
            tools::TYPE => self.type_text(session_id, &arguments),
            tools::KEY => self.key(session_id, &arguments),
            tools::INSTALL => self.install(session_id, &arguments),
            tools::LAUNCH => self.launch(session_id, &arguments),
            tools::LOGS => self.logs(session_id, &arguments),
            tools::CLOSE => self.close(session_id, &arguments),
            tools::SHARE => self.share(session_id, &arguments),
            tools::REVOKE => self.revoke(session_id, &arguments),
            other => self.automation(session_id, other, &arguments),
        };
        match outcome {
            Ok(Reply::Text(text)) => mcp_text(&text, false),
            Ok(Reply::Image { text, png }) => {
                let data = base64::engine::general_purpose::STANDARD.encode(png);
                json!({
                    "content": [
                        { "type": "text", "text": text },
                        { "type": "image", "data": data, "mimeType": "image/png" },
                    ],
                    "isError": false,
                })
            }
            Err(message) => mcp_text(&message, true),
        }
    }
}

fn mcp_text(text: &str, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error,
    })
}

fn emulator_error(error: EmulatorError) -> String {
    error.to_string()
}

fn same_worktree(first: &str, second: &str) -> bool {
    if first == second {
        return true;
    }
    matches!(
        (std::fs::canonicalize(first), std::fs::canonicalize(second)),
        (Ok(first), Ok(second)) if first == second
    )
}

fn is_usable_state(state: EmulatorSessionState) -> bool {
    matches!(
        state,
        EmulatorSessionState::Connected | EmulatorSessionState::Suspended
    )
}

fn ensure_usable(session: &EmulatorSession) -> Result<(), String> {
    if is_usable_state(session.state) {
        return Ok(());
    }
    let detail = match session.state {
        EmulatorSessionState::Disconnected => "is disconnected".to_owned(),
        EmulatorSessionState::Error => session
            .error
            .clone()
            .map(|error| format!("has an error: {error}"))
            .unwrap_or_else(|| "has an error".to_owned()),
        other => format!("is {}", session_state_text(other)),
    };
    Err(format!(
        "emulator session {} {detail}; call emulator_open to reconnect it",
        session.id
    ))
}

fn state_text(state: EmulatorSessionState) -> &'static str {
    session_state_text(state)
}

fn session_state_text(state: EmulatorSessionState) -> &'static str {
    match state {
        EmulatorSessionState::Starting => "starting",
        EmulatorSessionState::Booting => "booting",
        EmulatorSessionState::Connected => "connected",
        EmulatorSessionState::Disconnected => "disconnected",
        EmulatorSessionState::Suspended => "suspended",
        EmulatorSessionState::Stopping => "stopping",
        EmulatorSessionState::Error => "error",
        EmulatorSessionState::Stopped => "stopped",
    }
}

fn device_json(device: &crate::emulator::types::EmulatorDevice, kind: &str) -> Value {
    let state = match device.state {
        crate::emulator::types::EmulatorDeviceState::Shutdown => "shutdown",
        crate::emulator::types::EmulatorDeviceState::Booting => "booting",
        crate::emulator::types::EmulatorDeviceState::Booted => "booted",
        crate::emulator::types::EmulatorDeviceState::Unknown => "unknown",
    };
    json!({
        "id": device.id,
        "name": device.name,
        "kind": kind,
        "state": state,
        "detail": device.detail,
        "osVersion": device.os_version,
        "apiLevel": device.api_level,
        "available": device.is_available,
        "availabilityError": device.availability_error,
    })
}

fn session_json(origin: &EmulatorSessionOrigin, owned: bool) -> Value {
    json!({
        "sessionId": origin.session.id,
        "deviceId": origin.session.device_id,
        "deviceName": origin.session.device_name,
        "state": state_text(origin.session.state),
        "width": origin.session.width,
        "height": origin.session.height,
        "rotation": origin.session.rotation,
        "managed": origin.session.managed,
        "title": origin.session.title,
        "owned": owned,
        "shared": !owned,
        "error": origin.session.error,
    })
}

fn session_payload(session: &EmulatorSession, owned: bool) -> Value {
    json!({
        "sessionId": session.id,
        "deviceId": session.device_id,
        "deviceName": session.device_name,
        "state": state_text(session.state),
        "width": session.width,
        "height": session.height,
        "rotation": session.rotation,
        "managed": session.managed,
        "title": session.title,
        "owned": owned,
        "shared": !owned,
        "error": session.error,
    })
}

fn resolve_apk_path(worktree: &Path, relative: &str) -> Result<PathBuf, String> {
    let apk = resolve_inside(worktree, relative).map_err(|error| error.to_string())?;
    let metadata =
        std::fs::metadata(&apk).map_err(|error| format!("could not read {relative}: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("{relative} is not a regular file"));
    }
    let has_apk_extension = apk
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("apk"));
    if !has_apk_extension {
        return Err(format!("{relative} is not an .apk file"));
    }
    Ok(apk)
}

fn parse_button(raw: &str) -> Result<EmulatorButton, String> {
    let normalized = raw.trim().to_ascii_lowercase().replace('_', "");
    match normalized.as_str() {
        "home" => Ok(EmulatorButton::Home),
        "back" => Ok(EmulatorButton::Back),
        "recents" | "recent" | "overview" => Ok(EmulatorButton::Recents),
        "power" => Ok(EmulatorButton::Power),
        "volumeup" => Ok(EmulatorButton::VolumeUp),
        "volumedown" => Ok(EmulatorButton::VolumeDown),
        _ => Err(format!(
            "unknown button {raw}; use home, back, recents, power, volumeUp or volumeDown"
        )),
    }
}

fn required_string(arguments: &Value, name: &str) -> Result<String, String> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("{name} is required"))
}

fn required_text(arguments: &Value, name: &str) -> Result<String, String> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("{name} is required"))
}

fn optional_string(arguments: &Value, name: &str) -> Result<Option<String>, String> {
    match arguments.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => {
            let trimmed = value.trim();
            Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()))
        }
        Some(_) => Err(format!("{name} must be a string")),
    }
}

fn number_argument(arguments: &Value, name: &str) -> Result<f64, String> {
    let value = arguments
        .get(name)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("{name} is required and must be a number"))?;
    if !value.is_finite() {
        return Err(format!("{name} must be a finite number"));
    }
    Ok(value)
}

fn optional_u32(arguments: &Value, name: &str) -> Result<Option<u32>, String> {
    match arguments.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let parsed = value
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .ok_or_else(|| format!("{name} must be a non-negative integer"))?;
            Ok(Some(parsed))
        }
    }
}

fn optional_bool(arguments: &Value, name: &str) -> Result<Option<bool>, String> {
    match arguments.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("{name} must be a boolean")),
    }
}

fn optional_string_array(arguments: &Value, name: &str) -> Result<Option<Vec<String>>, String> {
    match arguments.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| format!("{name} must contain only strings"))?;
                values.push(text.to_owned());
            }
            Ok(Some(values))
        }
        Some(_) => Err(format!("{name} must be an array of strings")),
    }
}

#[cfg(test)]
#[path = "agent_bridge_tests.rs"]
mod tests;
