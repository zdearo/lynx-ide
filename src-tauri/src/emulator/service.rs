//! Emulator sessions: device ownership per worktree and terminal session, deduplicated streams,
//! visible/suspended lifecycle, disconnect versus shutdown, and cleanup on app exit.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::browser::{PageOwner, SessionOwners};
use crate::emulator::capabilities;
use crate::emulator::device::{self, AdbDeviceRow, ManagedProcess};
use crate::emulator::discovery::{self, AndroidSdkPaths};
use crate::emulator::error::EmulatorError;
use crate::emulator::input as adb_input;
use crate::emulator::input::ScreenSize;
use crate::emulator::links::{self, LinkRecord, LinkRegistry};
use crate::emulator::process;
use crate::emulator::stream::Stream;
use crate::emulator::types::{
    EmulatorAccessibilityNode, EmulatorDevice, EmulatorDeviceState, EmulatorInput, EmulatorLink,
    EmulatorLogEntry, EmulatorSession, EmulatorSessionState, EmulatorStopResult,
    EmulatorTouchPhase, EmulatorTouchPoint,
};
use crate::team::team_model::{TeamMember, TeamMemberKind};
use crate::team::team_service::TeamService;

/// The caller-visible origin of one emulator session, used by the CLI tool bridge for scoping.
#[derive(Debug, Clone)]
pub struct EmulatorSessionOrigin {
    pub session: EmulatorSession,
    pub owner_session: Option<String>,
    pub avd_name: Option<String>,
}

pub struct EmulatorService {
    state: Mutex<State>,
    gates: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    shutting_down: AtomicBool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TouchRoute {
    Control,
    Adb,
}

struct State {
    /// Every session record, including disconnected ones that can reconnect.
    sessions: HashMap<String, SessionRecord>,
    /// One stream and visibility set per attached device serial.
    devices: HashMap<String, Arc<DeviceHandle>>,
    /// Emulator processes Lynx started; keyed by AVD name.
    managed: HashMap<String, Arc<Mutex<ManagedProcess>>>,
    /// In-progress touch gesture per session.
    gestures: HashMap<String, Option<adb_input::GestureState>>,
    /// Active gesture route per session: once chosen, the gesture keeps it until End.
    touch_routes: HashMap<String, TouchRoute>,
    /// Manual Team canvas links between a live agent member session and an emulator session.
    links: LinkRegistry,
}

#[derive(Clone)]
struct SessionRecord {
    session: EmulatorSession,
    /// The terminal/agent session that opened or owns this emulator session, when known.
    owner_session: Option<String>,
    avd_name: Option<String>,
    is_emulator: bool,
    /// adb's transport id for the connection this session opened or reattached on.
    transport_id: Option<String>,
}

struct DeviceHandle {
    serial: String,
    device_name: String,
    avd_name: Option<String>,
    is_emulator: bool,
    started_by_lynx: bool,
    owner_worktree: Option<String>,
    stream: Mutex<Stream>,
    visible_sessions: Mutex<HashSet<String>>,
    screen: Mutex<Option<ScreenSize>>,
    rotation: Mutex<u32>,
    rotation_preference: Mutex<Option<adb_input::RotationPreference>>,
}

impl DeviceHandle {
    fn lock_stream(&self) -> MutexGuard<'_, Stream> {
        self.stream.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_session_visible(&self, session_id: &str, visible: bool) {
        let any = {
            let mut set = self
                .visible_sessions
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if visible {
                set.insert(session_id.to_owned());
            } else {
                set.remove(session_id);
            }
            !set.is_empty()
        };
        self.lock_stream().set_visible(any);
    }

    fn frame(&self, after: u32) -> Result<Vec<u8>, EmulatorError> {
        self.lock_stream()
            .frame(after)
            .map_err(EmulatorError::Stream)
    }

    fn cached_screen(&self) -> Option<ScreenSize> {
        *self.screen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn store_screen(&self, size: ScreenSize) {
        *self.screen.lock().unwrap_or_else(PoisonError::into_inner) = Some(size);
    }

    fn current_rotation(&self) -> u32 {
        *self.rotation.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_rotation(&self, rotation: u32) {
        *self.rotation.lock().unwrap_or_else(PoisonError::into_inner) = rotation;
    }

    fn save_rotation_preference(&self, preference: adb_input::RotationPreference) {
        *self
            .rotation_preference
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(preference);
    }

    fn has_rotation_preference(&self) -> bool {
        self.rotation_preference
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    fn restore_rotation_preference(&self, adb: Option<&std::path::Path>) {
        if self.started_by_lynx {
            return;
        }
        let preference = self
            .rotation_preference
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let (Some(adb), Some(preference)) = (adb, preference) else {
            return;
        };
        let _ = adb_input::restore_rotation_preference(adb, &self.serial, &preference);
    }
}

struct ResolvedTarget {
    serial: String,
    avd_name: Option<String>,
    device_name: String,
    is_emulator: bool,
    booted_now: bool,
}

impl EmulatorService {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                sessions: HashMap::new(),
                devices: HashMap::new(),
                managed: HashMap::new(),
                gestures: HashMap::new(),
                touch_routes: HashMap::new(),
                links: LinkRegistry::new(),
            }),
            gates: Mutex::new(HashMap::new()),
            shutting_down: AtomicBool::new(false),
        }
    }

    pub fn ensure_supported() -> Result<(), EmulatorError> {
        if cfg!(any(target_os = "linux", windows)) {
            Ok(())
        } else {
            Err(EmulatorError::Unsupported)
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn gate(&self, key: &str) -> Arc<Mutex<()>> {
        let mut gates = self.gates.lock().unwrap_or_else(PoisonError::into_inner);
        gates
            .entry(key.to_owned())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    pub fn list_devices(
        &self,
        _worktree_path: Option<&str>,
    ) -> Result<Vec<EmulatorDevice>, EmulatorError> {
        Self::ensure_supported()?;
        let sdk = discovery::discover_sdk().ok_or(EmulatorError::SdkMissing)?;
        let rows = device::list_adb_devices(&sdk)?;
        let authorized: Vec<AdbDeviceRow> = rows
            .iter()
            .filter(|row| row.state == "device")
            .cloned()
            .collect();
        let unavailable_physical: Vec<AdbDeviceRow> = rows
            .into_iter()
            .filter(|row| !row.is_emulator && row.state != "device")
            .collect();
        let avd_by_serial = device::running_avd_names(&sdk, &authorized);
        self.prune_managed(Some(&avd_by_serial));
        let avds = discovery::list_avds(&sdk)?;
        let mut booted_avds = HashSet::new();
        let mut devices = Vec::new();
        for row in authorized {
            let avd_name = avd_by_serial.get(&row.serial).cloned();
            if let Some(avd) = &avd_name {
                booted_avds.insert(avd.clone());
            }
            let detail = if row.is_emulator {
                "emulator"
            } else {
                "device"
            };
            let name = avd_name
                .clone()
                .or_else(|| row.model.clone())
                .unwrap_or_else(|| row.serial.clone());
            devices.push(EmulatorDevice {
                id: row.serial.clone(),
                name,
                state: EmulatorDeviceState::Booted,
                detail: Some(detail.to_owned()),
                os_version: None,
                api_level: None,
                is_available: true,
                availability_error: None,
                last_used_at: None,
            });
        }
        for row in unavailable_physical {
            let name = row.model.clone().unwrap_or_else(|| row.serial.clone());
            devices.push(EmulatorDevice {
                id: row.serial.clone(),
                name,
                state: EmulatorDeviceState::Unknown,
                detail: Some("device".to_owned()),
                os_version: None,
                api_level: None,
                is_available: false,
                availability_error: Some(unavailable_device_error(&row.state)),
                last_used_at: None,
            });
        }
        for avd in avds {
            if booted_avds.contains(&avd) {
                continue;
            }
            devices.push(EmulatorDevice {
                id: avd.clone(),
                name: avd.clone(),
                state: EmulatorDeviceState::Shutdown,
                detail: Some("avd".to_owned()),
                os_version: None,
                api_level: None,
                is_available: true,
                availability_error: None,
                last_used_at: None,
            });
        }
        Ok(devices)
    }

    pub fn open(
        &self,
        worktree_path: &str,
        device: Option<&str>,
        owner_session: Option<&str>,
        visible: bool,
    ) -> Result<EmulatorSession, EmulatorError> {
        Self::ensure_supported()?;
        if worktree_path.trim().is_empty() {
            return Err(EmulatorError::InvalidArgument(
                "worktree path cannot be empty".to_owned(),
            ));
        }
        let owner_session = owner_session
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EmulatorError::NotAllowed("Lynx is closing".to_owned()));
        }
        let existing = {
            let state = self.lock_state();
            find_existing_session(&state, worktree_path, owner_session, device)
        };
        if let Some(record) = existing {
            return self.reopen_existing(&record.session.id, visible);
        }
        let sdk = discovery::discover_sdk().ok_or(EmulatorError::SdkMissing)?;
        let resolved = self.resolve_target(&sdk, worktree_path, device)?;
        let handle = self.ensure_device(&sdk, &resolved, worktree_path)?;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EmulatorError::NotAllowed("Lynx is closing".to_owned()));
        }
        let screen = Self::fill_screen(&sdk, &handle);
        let rotation = adb_input::read_device_rotation(&sdk.adb, &handle.serial)
            .unwrap_or_else(|| handle.current_rotation());
        handle.set_rotation(rotation);
        let managed = handle.started_by_lynx
            && handle
                .owner_worktree
                .as_deref()
                .is_none_or(|owner| owner == worktree_path);
        let session = EmulatorSession {
            id: uuid::Uuid::new_v4().to_string(),
            worktree_path: worktree_path.to_owned(),
            device_id: handle.serial.clone(),
            device_name: handle.device_name.clone(),
            state: if visible {
                EmulatorSessionState::Connected
            } else {
                EmulatorSessionState::Suspended
            },
            width: screen.map(|size| size.width),
            height: screen.map(|size| size.height),
            rotation,
            error: None,
            managed,
            title: None,
        };
        let transport_id = current_device_connection(&handle.serial)?
            .and_then(|connection| connection.transport_id);
        let record = SessionRecord {
            session: session.clone(),
            owner_session: owner_session.map(str::to_owned),
            avd_name: handle.avd_name.clone(),
            is_emulator: handle.is_emulator,
            transport_id,
        };
        let duplicate = {
            let mut state = self.lock_state();
            if let Some(existing) =
                find_existing_session(&state, worktree_path, owner_session, Some(&handle.serial))
            {
                Some(existing.session.id)
            } else {
                state.sessions.insert(session.id.clone(), record);
                state.gestures.insert(session.id.clone(), None);
                for linked in state.sessions.values_mut() {
                    if linked.session.device_id == handle.serial {
                        linked.session.rotation = rotation;
                    }
                }
                None
            }
        };
        if let Some(existing_id) = duplicate {
            return self.reopen_existing(&existing_id, visible);
        }
        handle.set_session_visible(&session.id, visible);
        Ok(session)
    }

    pub fn sessions(&self, worktree_path: Option<&str>) -> Vec<EmulatorSession> {
        let state = self.lock_state();
        let mut sessions: Vec<EmulatorSession> = state
            .sessions
            .values()
            .filter(|record| worktree_path.is_none_or(|path| record.session.worktree_path == path))
            .map(|record| record.session.clone())
            .collect();
        sessions.sort_by(|left, right| {
            left.worktree_path
                .cmp(&right.worktree_path)
                .then_with(|| left.id.cmp(&right.id))
        });
        sessions
    }

    pub fn session_by_id(&self, session_id: &str) -> Result<EmulatorSession, EmulatorError> {
        let state = self.lock_state();
        state
            .sessions
            .get(session_id)
            .map(|record| record.session.clone())
            .ok_or_else(|| EmulatorError::SessionNotFound(session_id.to_owned()))
    }

    pub fn set_visibility(
        &self,
        session_id: &str,
        visible: bool,
    ) -> Result<EmulatorSession, EmulatorError> {
        Self::ensure_supported()?;
        let (handle, updated, stream_visible) = {
            let mut state = self.lock_state();
            let Some(record) = state.sessions.get_mut(session_id) else {
                return Err(EmulatorError::SessionNotFound(session_id.to_owned()));
            };
            let serial = record.session.device_id.clone();
            let previous = record.session.state;
            record.session.state = match (previous, visible) {
                (EmulatorSessionState::Connected, false)
                | (EmulatorSessionState::Suspended, false) => EmulatorSessionState::Suspended,
                (EmulatorSessionState::Connected, true)
                | (EmulatorSessionState::Suspended, true) => EmulatorSessionState::Connected,
                (other, _) => other,
            };
            let updated = record.session.clone();
            let handle = state.devices.get(&serial).cloned();
            let stream_visible = updated.state == EmulatorSessionState::Connected && visible;
            (handle, updated, stream_visible)
        };
        if let Some(handle) = handle {
            handle.set_session_visible(session_id, stream_visible);
        }
        Ok(updated)
    }

    pub fn disconnect(&self, session_id: &str) -> Result<EmulatorSession, EmulatorError> {
        Self::ensure_supported()?;
        let (handle, updated, still_attached) = {
            let mut state = self.lock_state();
            let Some(record) = state.sessions.get(session_id).cloned() else {
                return Err(EmulatorError::SessionNotFound(session_id.to_owned()));
            };
            let serial = record.session.device_id.clone();
            let mut updated = record.session;
            updated.state = EmulatorSessionState::Disconnected;
            updated.error = None;
            if let Some(record) = state.sessions.get_mut(session_id) {
                record.session = updated.clone();
            }
            state.gestures.remove(session_id);
            state.touch_routes.remove(session_id);
            state.links.remove_session(session_id);
            let handle = state.devices.get(&serial).cloned();
            let still_attached = state.sessions.values().any(|candidate| {
                candidate.session.id != session_id
                    && candidate.session.device_id == serial
                    && is_attached_state(candidate.session.state)
            });
            if !still_attached {
                state.devices.remove(&serial);
            }
            (handle, updated, still_attached)
        };
        if let Some(handle) = handle {
            handle.set_session_visible(session_id, false);
            if !still_attached && !handle.started_by_lynx {
                let adb = discovery::discover_sdk().map(|sdk| sdk.adb);
                handle.restore_rotation_preference(adb.as_deref());
            }
        }
        Ok(updated)
    }

    pub fn reconnect(&self, session_id: &str) -> Result<EmulatorSession, EmulatorError> {
        Self::ensure_supported()?;
        self.reattach(session_id, true)
    }

    pub fn resume(&self, session_id: &str) -> Result<EmulatorSession, EmulatorError> {
        Self::ensure_supported()?;
        let state = {
            let state = self.lock_state();
            let Some(record) = state.sessions.get(session_id) else {
                return Err(EmulatorError::SessionNotFound(session_id.to_owned()));
            };
            record.session.state
        };
        match state {
            EmulatorSessionState::Disconnected
            | EmulatorSessionState::Error
            | EmulatorSessionState::Stopped => self.reattach(session_id, true),
            EmulatorSessionState::Suspended | EmulatorSessionState::Connected => {
                let has_handle = {
                    let state = self.lock_state();
                    state
                        .sessions
                        .get(session_id)
                        .is_some_and(|record| state.devices.contains_key(&record.session.device_id))
                };
                if has_handle {
                    self.set_visibility(session_id, true)
                } else {
                    self.reattach(session_id, true)
                }
            }
            _ => self.reattach(session_id, true),
        }
    }

    pub fn rotate(
        &self,
        session_id: &str,
        rotation: u32,
    ) -> Result<EmulatorSession, EmulatorError> {
        Self::ensure_supported()?;
        adb_rotation(rotation)?;
        let (adb, serial, handle, _) = self.session_runtime(session_id)?;
        if !handle.started_by_lynx && !handle.has_rotation_preference() {
            let preference = adb_input::capture_rotation_preference(&adb, &serial)?;
            handle.save_rotation_preference(preference);
        }
        adb_input::rotate(&adb, &serial, rotation, &handle.screen)?;
        handle.set_rotation(rotation);
        let mut state = self.lock_state();
        for record in state.sessions.values_mut() {
            if record.session.device_id == serial {
                record.session.rotation = rotation;
            }
        }
        let Some(record) = state.sessions.get(session_id) else {
            return Err(EmulatorError::SessionNotFound(session_id.to_owned()));
        };
        Ok(record.session.clone())
    }

    pub fn input(&self, session_id: &str, input: &EmulatorInput) -> Result<(), EmulatorError> {
        Self::ensure_supported()?;
        if let EmulatorInput::Rotate { rotation } = input {
            let _ = self.rotate(session_id, *rotation)?;
            return Ok(());
        }
        self.ensure_input_allowed(session_id)?;
        let (adb, serial, handle, rotation) = self.session_runtime(session_id)?;
        match input {
            EmulatorInput::Touch { points } => {
                validate_touch_points(points)?;
                if points.is_empty() {
                    return Ok(());
                }
                let mut route = {
                    let state = self.lock_state();
                    state.touch_routes.get(session_id).copied()
                };
                for point in points {
                    match route {
                        None => {
                            if point.phase != EmulatorTouchPhase::Begin {
                                continue;
                            }
                            let control =
                                handle.lock_stream().send_touch(std::slice::from_ref(point));
                            match control {
                                Ok(true) => {
                                    route = Some(TouchRoute::Control);
                                    let mut state = self.lock_state();
                                    state.gestures.remove(session_id);
                                    state
                                        .touch_routes
                                        .insert(session_id.to_owned(), TouchRoute::Control);
                                }
                                Ok(false) => {
                                    route = Some(TouchRoute::Adb);
                                    let commands = {
                                        let mut state = self.lock_state();
                                        state
                                            .touch_routes
                                            .insert(session_id.to_owned(), TouchRoute::Adb);
                                        let gesture = state
                                            .gestures
                                            .entry(session_id.to_owned())
                                            .or_insert(None);
                                        adb_input::touch_commands(
                                            gesture,
                                            std::slice::from_ref(point),
                                            Instant::now(),
                                        )?
                                    };
                                    if let Err(error) = send_adb_touch_commands(
                                        &adb, &serial, &commands, &handle, rotation,
                                    ) {
                                        let mut state = self.lock_state();
                                        state.touch_routes.remove(session_id);
                                        state.gestures.remove(session_id);
                                        return Err(error);
                                    }
                                }
                                Err(error) => {
                                    let mut state = self.lock_state();
                                    state.touch_routes.remove(session_id);
                                    state.gestures.remove(session_id);
                                    return Err(EmulatorError::Stream(error));
                                }
                            }
                        }
                        Some(TouchRoute::Control) => {
                            let is_end = point.phase == EmulatorTouchPhase::End;
                            let result =
                                handle.lock_stream().send_touch(std::slice::from_ref(point));
                            if is_end {
                                route = None;
                                let mut state = self.lock_state();
                                state.touch_routes.remove(session_id);
                            }
                            match result {
                                Ok(true) | Ok(false) => {}
                                Err(error) => {
                                    let mut state = self.lock_state();
                                    state.touch_routes.remove(session_id);
                                    state.gestures.remove(session_id);
                                    return Err(EmulatorError::Stream(error));
                                }
                            }
                        }
                        Some(TouchRoute::Adb) => {
                            let is_end = point.phase == EmulatorTouchPhase::End;
                            let commands = {
                                let mut state = self.lock_state();
                                let gesture =
                                    state.gestures.entry(session_id.to_owned()).or_insert(None);
                                adb_input::touch_commands(
                                    gesture,
                                    std::slice::from_ref(point),
                                    Instant::now(),
                                )?
                            };
                            if let Err(error) =
                                send_adb_touch_commands(&adb, &serial, &commands, &handle, rotation)
                            {
                                let mut state = self.lock_state();
                                state.touch_routes.remove(session_id);
                                state.gestures.remove(session_id);
                                return Err(error);
                            }
                            if is_end {
                                route = None;
                                let mut state = self.lock_state();
                                state.touch_routes.remove(session_id);
                                state.gestures.remove(session_id);
                            }
                        }
                    }
                }
                Ok(())
            }
            other => adb_input::send(&adb, &serial, other, &handle.screen, rotation),
        }
    }

    pub fn frame(&self, session_id: &str, after: u32) -> Result<Vec<u8>, EmulatorError> {
        let (session_state, handle) = {
            let state = self.lock_state();
            let Some(record) = state.sessions.get(session_id) else {
                return Err(EmulatorError::SessionNotFound(session_id.to_owned()));
            };
            let session_state = record.session.state;
            let handle = state.devices.get(&record.session.device_id).cloned();
            (session_state, handle)
        };
        if session_state != EmulatorSessionState::Connected {
            return Ok(Vec::new());
        }
        match handle {
            Some(handle) => handle.frame(after),
            None => Ok(Vec::new()),
        }
    }

    pub fn stop(&self, session_id: &str) -> Result<EmulatorStopResult, EmulatorError> {
        Self::ensure_supported()?;
        let record = {
            let state = self.lock_state();
            state
                .sessions
                .get(session_id)
                .cloned()
                .ok_or_else(|| EmulatorError::SessionNotFound(session_id.to_owned()))?
        };
        let serial = record.session.device_id.clone();
        let mut removed_sessions = Vec::new();
        let mut shutdown = false;
        let mut reason = None;
        if record.session.managed {
            let managed = self.take_managed(&serial, record.avd_name.as_deref());
            if !managed.is_empty() {
                let device = {
                    let mut state = self.lock_state();
                    let ids: Vec<String> = state
                        .sessions
                        .values()
                        .filter(|candidate| candidate.session.device_id == serial)
                        .map(|candidate| candidate.session.id.clone())
                        .collect();
                    for id in &ids {
                        state.sessions.remove(id);
                        state.gestures.remove(id);
                        state.touch_routes.remove(id);
                        state.links.remove_session(id);
                        removed_sessions.push(id.clone());
                    }
                    state.devices.remove(&serial)
                };
                drop(device);
                let adb = discovery::discover_sdk().map(|sdk| sdk.adb);
                for process in managed {
                    device::terminate_managed(adb.as_deref(), &process);
                }
                shutdown = true;
            } else {
                reason =
                    Some("the emulator is no longer running; the session was closed".to_owned());
            }
        } else {
            reason = Some(
                "the device was not started by Lynx; it was disconnected, not shut down".to_owned(),
            );
        }
        if removed_sessions.is_empty() {
            let (handle, still_attached) = {
                let mut state = self.lock_state();
                let removed = state.sessions.remove(session_id);
                state.gestures.remove(session_id);
                state.touch_routes.remove(session_id);
                state.links.remove_session(session_id);
                if removed.is_some() {
                    removed_sessions.push(session_id.to_owned());
                }
                let handle = state.devices.get(&serial).cloned();
                let still_attached = state.sessions.values().any(|candidate| {
                    candidate.session.device_id == serial
                        && is_attached_state(candidate.session.state)
                });
                if !still_attached {
                    state.devices.remove(&serial);
                }
                (handle, still_attached)
            };
            if let Some(handle) = handle {
                handle.set_session_visible(session_id, false);
                if !still_attached && !handle.started_by_lynx {
                    let adb = discovery::discover_sdk().map(|sdk| sdk.adb);
                    handle.restore_rotation_preference(adb.as_deref());
                }
            }
        }
        Ok(EmulatorStopResult {
            removed_sessions,
            shutdown,
            reason,
        })
    }

    pub fn screenshot_png(&self, session_id: &str) -> Result<Vec<u8>, EmulatorError> {
        Self::ensure_supported()?;
        let (adb, serial) = self.session_adb(session_id)?;
        capabilities::screenshot_png(&adb, &serial)
    }

    pub fn accessibility_tree(
        &self,
        session_id: &str,
    ) -> Result<EmulatorAccessibilityNode, EmulatorError> {
        Self::ensure_supported()?;
        let (adb, serial) = self.session_adb(session_id)?;
        capabilities::dump_accessibility_tree(&adb, &serial)
    }

    pub fn install_apk(
        &self,
        session_id: &str,
        apk_path: &str,
        reinstall: bool,
    ) -> Result<(), EmulatorError> {
        Self::ensure_supported()?;
        let (adb, serial) = self.session_adb(session_id)?;
        capabilities::install_apk(&adb, &serial, std::path::Path::new(apk_path), reinstall)
    }

    pub fn launch_app(
        &self,
        session_id: &str,
        package: &str,
        activity: Option<&str>,
    ) -> Result<(), EmulatorError> {
        Self::ensure_supported()?;
        let (adb, serial) = self.session_adb(session_id)?;
        capabilities::launch_app(&adb, &serial, package, activity)
    }

    pub fn logcat(
        &self,
        session_id: &str,
        lines: Option<u32>,
        filters: Option<&[String]>,
    ) -> Result<Vec<EmulatorLogEntry>, EmulatorError> {
        Self::ensure_supported()?;
        let (adb, serial) = self.session_adb(session_id)?;
        capabilities::logcat(&adb, &serial, lines, filters)
    }

    /// The session record with its owner and device identity, for the CLI access checks.
    pub fn session_origin(&self, session_id: &str) -> Result<EmulatorSessionOrigin, EmulatorError> {
        let state = self.lock_state();
        let record = state
            .sessions
            .get(session_id)
            .ok_or_else(|| EmulatorError::SessionNotFound(session_id.to_owned()))?;
        Ok(EmulatorSessionOrigin {
            session: record.session.clone(),
            owner_session: record.owner_session.clone(),
            avd_name: record.avd_name.clone(),
        })
    }

    /// The manual canvas links for one local worktree, pruning links whose agent session,
    /// emulator session or adb device connection is no longer current.
    pub fn links(
        &self,
        worktree_path: &str,
        team: &TeamService,
        owners: &SessionOwners,
    ) -> Result<Vec<EmulatorLink>, EmulatorError> {
        Self::ensure_supported()?;
        links::validate_local_worktree(worktree_path)?;
        let members = team.members().map_err(|error| {
            EmulatorError::NotAllowed(format!("could not read the Team: {error}"))
        })?;
        let in_worktree = {
            let state = self.lock_state();
            let mut local = Vec::new();
            for record in state.links.records() {
                if links::same_worktree(&record.worktree_path, worktree_path) {
                    local.push((
                        record.clone(),
                        state.sessions.get(&record.session_id).cloned(),
                    ));
                }
            }
            local
        };
        let original_local: Vec<LinkRecord> = in_worktree
            .iter()
            .map(|(record, _)| record.clone())
            .collect();
        let mut kept_local = Vec::new();
        let mut connections: HashMap<String, Option<DeviceConnection>> = HashMap::new();
        for (record, session) in in_worktree {
            let Some(session) = session else {
                continue;
            };
            if !link_session_matches(&session, &record, worktree_path)
                || !link_member_matches(&members, owners, &record, worktree_path)
            {
                continue;
            }
            let connection = connections
                .entry(record.device_id.clone())
                .or_insert_with(|| current_device_connection(&record.device_id).ok().flatten());
            let Some(connection) = connection.as_ref() else {
                continue;
            };
            if connection.transport_id != record.transport_id {
                continue;
            }
            kept_local.push(record);
        }
        let mut state = self.lock_state();
        let current = state.links.records().to_vec();
        let mut rebuilt = Vec::with_capacity(current.len());
        for record in current {
            if links::same_worktree(&record.worktree_path, worktree_path)
                && original_local.iter().any(|original| original == &record)
                && !kept_local.iter().any(|kept| kept == &record)
            {
                continue;
            }
            rebuilt.push(record);
        }
        let mut public: Vec<EmulatorLink> = rebuilt
            .iter()
            .filter(|record| links::same_worktree(&record.worktree_path, worktree_path))
            .map(LinkRecord::public)
            .collect();
        public.sort_by(|left, right| {
            left.session_id
                .cmp(&right.session_id)
                .then_with(|| left.member_id.cmp(&right.member_id))
        });
        state.links.replace(rebuilt);
        Ok(public)
    }

    /// Adds or removes one manual canvas edge. Only the person's own device sessions (without an
    /// agent owner) can be linked; agent-started AVDs keep the legacy Team share. The link is bound
    /// to the member's current live session, the emulator session id and the adb connection.
    pub fn set_link(
        &self,
        session_id: &str,
        member_id: &str,
        connected: bool,
        team: &TeamService,
        owners: &SessionOwners,
    ) -> Result<Vec<EmulatorLink>, EmulatorError> {
        Self::ensure_supported()?;
        let session_id = session_id.trim();
        let member_id = member_id.trim();
        if session_id.is_empty() {
            return Err(EmulatorError::InvalidArgument(
                "session id cannot be empty".to_owned(),
            ));
        }
        if member_id.is_empty() {
            return Err(EmulatorError::InvalidArgument(
                "member id cannot be empty".to_owned(),
            ));
        }
        let origin = self.session_origin(session_id)?;
        let worktree_path = origin.session.worktree_path.clone();
        links::validate_local_worktree(&worktree_path)?;
        if connected && origin.owner_session.is_some() {
            return Err(EmulatorError::NotAllowed(
                "manual emulator links apply only to the person's devices; use the Team share for an agent-started AVD"
                    .to_owned(),
            ));
        }
        let members = team.members().map_err(|error| {
            EmulatorError::NotAllowed(format!("could not read the Team: {error}"))
        })?;
        let (member, member_session) =
            links::eligible_live_member(&members, owners, &worktree_path, member_id)?;
        if connected {
            let record = {
                let state = self.lock_state();
                state
                    .sessions
                    .get(session_id)
                    .cloned()
                    .ok_or_else(|| EmulatorError::SessionNotFound(session_id.to_owned()))?
            };
            if record.owner_session.is_some() {
                return Err(EmulatorError::NotAllowed(
                    "manual emulator links apply only to the person's devices; use the Team share for an agent-started AVD"
                        .to_owned(),
                ));
            }
            if !matches!(
                record.session.state,
                EmulatorSessionState::Connected | EmulatorSessionState::Suspended
            ) {
                return Err(EmulatorError::NotAllowed(format!(
                    "emulator session {session_id} is not connected"
                )));
            }
            let connection = current_device_connection(&record.session.device_id)?
                .ok_or_else(|| {
                    EmulatorError::NotAllowed(format!(
                        "device {} is no longer connected to adb; reconnect it and link again on the canvas",
                        record.session.device_id
                    ))
                })?;
            if connection.transport_id != record.transport_id {
                return Err(EmulatorError::NotAllowed(format!(
                    "device {} changed since this session opened; reconnect the session on the canvas before linking it",
                    record.session.device_id
                )));
            }
            {
                let mut state = self.lock_state();
                let Some(current) = state.sessions.get(session_id).cloned() else {
                    return Err(EmulatorError::SessionNotFound(session_id.to_owned()));
                };
                if current.owner_session.is_some()
                    || !session_record_identity_matches(&record, &current)
                    || !matches!(
                        current.session.state,
                        EmulatorSessionState::Connected | EmulatorSessionState::Suspended
                    )
                {
                    return Err(EmulatorError::NotAllowed(format!(
                        "emulator session {session_id} changed while linking; try again"
                    )));
                }
                state.links.set(LinkRecord {
                    session_id: session_id.to_owned(),
                    member_id: member.id.clone(),
                    member_session_id: member_session,
                    worktree_path: current.session.worktree_path.clone(),
                    device_id: current.session.device_id.clone(),
                    device_name: current.session.device_name.clone(),
                    avd_name: current.avd_name.clone(),
                    managed: current.session.managed,
                    transport_id: connection.transport_id,
                });
            }
        } else {
            let mut state = self.lock_state();
            state.links.remove(session_id, &member.id);
        }
        self.links(&worktree_path, team, owners)
    }

    /// Whether a manual link grants this exact member session Use access right now. Invalid links
    /// and connections whose adb transport changed are dropped as soon as they are checked.
    pub(crate) fn link_allows(
        &self,
        session_id: &str,
        member_id: &str,
        member_session_id: &str,
    ) -> bool {
        let record = {
            let mut state = self.lock_state();
            let Some(record) = state
                .links
                .records()
                .iter()
                .find(|record| record.session_id == session_id && record.member_id == member_id)
                .cloned()
            else {
                return false;
            };
            let valid = record.member_session_id == member_session_id
                && state.sessions.get(session_id).is_some_and(|session| {
                    link_session_matches(session, &record, &session.session.worktree_path)
                });
            if !valid {
                state.links.remove(session_id, member_id);
                return false;
            }
            record
        };
        let Some(connection) = current_device_connection(&record.device_id).ok().flatten() else {
            let mut state = self.lock_state();
            if state
                .links
                .records()
                .iter()
                .any(|current| current == &record)
            {
                state.links.remove(session_id, member_id);
            }
            return false;
        };
        if connection.transport_id != record.transport_id {
            let mut state = self.lock_state();
            if state
                .links
                .records()
                .iter()
                .any(|current| current == &record)
            {
                state.links.remove(session_id, member_id);
            }
            return false;
        }
        let state = self.lock_state();
        state
            .links
            .records()
            .iter()
            .any(|current| current == &record)
            && state.sessions.get(session_id).is_some_and(|session| {
                record.member_session_id == member_session_id
                    && link_session_matches(session, &record, &session.session.worktree_path)
            })
    }

    /// Closes only `session_id`. An emulator Lynx started for this worktree is shut down when no
    /// other attached session is using it; an external or shared device keeps running.
    pub fn close_session(&self, session_id: &str) -> Result<EmulatorStopResult, EmulatorError> {
        Self::ensure_supported()?;
        let (record, remaining_attached, handle) = {
            let mut state = self.lock_state();
            let Some(record) = state.sessions.get(session_id).cloned() else {
                return Err(EmulatorError::SessionNotFound(session_id.to_owned()));
            };
            state.sessions.remove(session_id);
            state.gestures.remove(session_id);
            state.touch_routes.remove(session_id);
            state.links.remove_session(session_id);
            let serial = record.session.device_id.clone();
            let remaining_attached = state.sessions.values().any(|candidate| {
                candidate.session.device_id == serial && is_attached_state(candidate.session.state)
            });
            let handle = state.devices.get(&serial).cloned();
            if !remaining_attached {
                state.devices.remove(&serial);
            }
            (record, remaining_attached, handle)
        };
        if let Some(handle) = &handle {
            handle.set_session_visible(session_id, false);
            if !remaining_attached && !handle.started_by_lynx {
                let adb = discovery::discover_sdk().map(|sdk| sdk.adb);
                handle.restore_rotation_preference(adb.as_deref());
            }
        }
        let mut shutdown = false;
        let mut reason = None;
        if remaining_attached {
            reason = Some("other emulator sessions are still using this device".to_owned());
        } else if record.session.managed {
            let serial = record.session.device_id.clone();
            let managed = self.take_managed(&serial, record.avd_name.as_deref());
            if managed.is_empty() {
                reason =
                    Some("the emulator is no longer running; the session was closed".to_owned());
            } else {
                let adb = discovery::discover_sdk().map(|sdk| sdk.adb);
                for process in managed {
                    device::terminate_managed(adb.as_deref(), &process);
                }
                shutdown = true;
            }
        } else {
            reason = Some("the device was not started by Lynx; it was kept running".to_owned());
        }
        Ok(EmulatorStopResult {
            removed_sessions: vec![session_id.to_owned()],
            shutdown,
            reason,
        })
    }

    /// Stops every Lynx-started emulator and drops every stream. Called when the app exits.
    pub fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let (devices, managed) = {
            let mut state = self.lock_state();
            state.sessions.clear();
            state.gestures.clear();
            state.touch_routes.clear();
            state.links.clear();
            let devices = state
                .devices
                .drain()
                .map(|(_, handle)| handle)
                .collect::<Vec<_>>();
            let managed = state
                .managed
                .drain()
                .map(|(_, process)| process)
                .collect::<Vec<_>>();
            (devices, managed)
        };
        let adb = discovery::discover_sdk().map(|sdk| sdk.adb);
        for handle in &devices {
            handle.restore_rotation_preference(adb.as_deref());
        }
        drop(devices);
        for process in managed {
            device::terminate_managed(adb.as_deref(), &process);
        }
    }

    fn reopen_existing(
        &self,
        session_id: &str,
        visible: bool,
    ) -> Result<EmulatorSession, EmulatorError> {
        let (state, has_handle) = {
            let state = self.lock_state();
            let record = state
                .sessions
                .get(session_id)
                .ok_or_else(|| EmulatorError::SessionNotFound(session_id.to_owned()))?;
            (
                record.session.state,
                state.devices.contains_key(&record.session.device_id),
            )
        };
        match state {
            EmulatorSessionState::Disconnected
            | EmulatorSessionState::Error
            | EmulatorSessionState::Stopped => self.reattach(session_id, visible),
            _ if has_handle => self.set_visibility(session_id, visible),
            _ => self.reattach(session_id, visible),
        }
    }

    fn reattach(&self, session_id: &str, visible: bool) -> Result<EmulatorSession, EmulatorError> {
        let result = self.reattach_inner(session_id, visible);
        if let Err(error) = &result {
            self.mark_error(session_id, error);
        }
        result
    }

    fn reattach_inner(
        &self,
        session_id: &str,
        visible: bool,
    ) -> Result<EmulatorSession, EmulatorError> {
        let record = {
            let state = self.lock_state();
            state
                .sessions
                .get(session_id)
                .cloned()
                .ok_or_else(|| EmulatorError::SessionNotFound(session_id.to_owned()))?
        };
        let sdk = discovery::discover_sdk().ok_or(EmulatorError::SdkMissing)?;
        let rows = device::list_adb_devices(&sdk)?;
        let Some(row) = rows
            .into_iter()
            .find(|row| row.serial == record.session.device_id)
        else {
            return Err(EmulatorError::DeviceNotFound(format!(
                "{} is no longer connected to adb",
                record.session.device_id
            )));
        };
        if row.state != "device" {
            return Err(EmulatorError::DeviceUnavailable {
                serial: row.serial,
                state: row.state,
            });
        }
        if record.is_emulator != row.is_emulator {
            return Err(EmulatorError::NotAllowed(format!(
                "{} now identifies a different kind of device",
                row.serial
            )));
        }
        let avd_name = if row.is_emulator {
            let Some(actual) = device::running_avd_name(&sdk, &row.serial) else {
                return Err(EmulatorError::NotAllowed(format!(
                    "could not verify the AVD running on {}",
                    row.serial
                )));
            };
            if let Some(expected) = record.avd_name.as_deref()
                && expected != actual
            {
                return Err(EmulatorError::NotAllowed(format!(
                    "{} now runs AVD {actual}, not {expected}",
                    row.serial
                )));
            }
            Some(actual)
        } else {
            if record.avd_name.is_some() {
                return Err(EmulatorError::NotAllowed(format!(
                    "{} no longer identifies the expected Android emulator",
                    row.serial
                )));
            }
            None
        };
        let transport_id = current_device_connection(&row.serial)?
            .ok_or_else(|| {
                EmulatorError::DeviceNotFound(format!(
                    "{} is no longer connected to adb",
                    row.serial
                ))
            })?
            .transport_id;
        self.reap_managed_mismatched(&row.serial, avd_name.as_deref(), row.is_emulator);
        let resolved = ResolvedTarget {
            serial: row.serial.clone(),
            avd_name: avd_name.clone(),
            device_name: record.session.device_name.clone(),
            is_emulator: row.is_emulator,
            booted_now: false,
        };
        let handle = self.ensure_device(&sdk, &resolved, &record.session.worktree_path)?;
        let screen = Self::fill_screen(&sdk, &handle);
        let rotation = adb_input::read_device_rotation(&sdk.adb, &row.serial)
            .unwrap_or_else(|| handle.current_rotation());
        handle.set_rotation(rotation);
        let previous_managed = record.session.managed;
        let previous_avd = record.avd_name.clone();
        let previous_device = (
            record.session.device_id.clone(),
            record.session.device_name.clone(),
        );
        let previous_transport = record.transport_id.clone();
        let mut updated = record.session;
        updated.state = if visible {
            EmulatorSessionState::Connected
        } else {
            EmulatorSessionState::Suspended
        };
        updated.error = None;
        updated.rotation = rotation;
        updated.managed = handle.started_by_lynx
            && handle
                .owner_worktree
                .as_deref()
                .is_none_or(|owner| owner == updated.worktree_path);
        if let Some(size) = screen {
            updated.width = Some(size.width);
            updated.height = Some(size.height);
        }
        {
            let mut state = self.lock_state();
            let linked_serial = updated.device_id.clone();
            let linked_rotation = updated.rotation;
            let current_avd = {
                let Some(record) = state.sessions.get_mut(session_id) else {
                    return Err(EmulatorError::SessionNotFound(session_id.to_owned()));
                };
                record.session = updated.clone();
                if record.avd_name.is_none() {
                    record.avd_name = avd_name;
                }
                record.transport_id = transport_id.clone();
                record.avd_name.clone()
            };
            if updated.managed != previous_managed
                || current_avd != previous_avd
                || transport_id != previous_transport
                || (updated.device_id.clone(), updated.device_name.clone()) != previous_device
            {
                state.links.remove_session(session_id);
            }
            for linked in state.sessions.values_mut() {
                if linked.session.device_id == linked_serial {
                    linked.session.rotation = linked_rotation;
                }
            }
        }
        handle.set_session_visible(session_id, visible);
        Ok(updated)
    }

    fn mark_error(&self, session_id: &str, error: &EmulatorError) {
        let mut state = self.lock_state();
        if let Some(record) = state.sessions.get_mut(session_id) {
            record.session.state = EmulatorSessionState::Error;
            record.session.error = Some(error.to_string());
        }
        state.links.remove_session(session_id);
    }

    fn ensure_input_allowed(&self, session_id: &str) -> Result<(), EmulatorError> {
        let state = self.lock_state();
        let record = state
            .sessions
            .get(session_id)
            .ok_or_else(|| EmulatorError::SessionNotFound(session_id.to_owned()))?;
        match record.session.state {
            EmulatorSessionState::Connected | EmulatorSessionState::Suspended => Ok(()),
            EmulatorSessionState::Disconnected => Err(EmulatorError::NotAllowed(
                "the emulator session is disconnected".to_owned(),
            )),
            EmulatorSessionState::Error => Err(EmulatorError::NotAllowed(
                record
                    .session
                    .error
                    .clone()
                    .unwrap_or_else(|| "the emulator session has an error".to_owned()),
            )),
            _ => Err(EmulatorError::NotAllowed(
                "the emulator session is not connected".to_owned(),
            )),
        }
    }

    fn active_session_serial_and_rotation(
        &self,
        session_id: &str,
    ) -> Result<(String, u32), EmulatorError> {
        let state = self.lock_state();
        let record = state
            .sessions
            .get(session_id)
            .ok_or_else(|| EmulatorError::SessionNotFound(session_id.to_owned()))?;
        match record.session.state {
            EmulatorSessionState::Connected | EmulatorSessionState::Suspended => {
                Ok((record.session.device_id.clone(), record.session.rotation))
            }
            EmulatorSessionState::Disconnected => Err(EmulatorError::NotAllowed(
                "the emulator session is disconnected".to_owned(),
            )),
            EmulatorSessionState::Error => Err(EmulatorError::NotAllowed(
                record
                    .session
                    .error
                    .clone()
                    .unwrap_or_else(|| "the emulator session has an error".to_owned()),
            )),
            _ => Err(EmulatorError::NotAllowed(
                "the emulator session is not connected".to_owned(),
            )),
        }
    }

    pub(crate) fn session_adb(&self, session_id: &str) -> Result<(PathBuf, String), EmulatorError> {
        let (serial, _) = self.active_session_serial_and_rotation(session_id)?;
        let sdk = discovery::discover_sdk().ok_or(EmulatorError::SdkMissing)?;
        Ok((sdk.adb, serial))
    }

    fn session_runtime(
        &self,
        session_id: &str,
    ) -> Result<(PathBuf, String, Arc<DeviceHandle>, u32), EmulatorError> {
        let (serial, _) = self.active_session_serial_and_rotation(session_id)?;
        let handle = {
            let state = self.lock_state();
            state.devices.get(&serial).cloned()
        };
        let handle = handle.ok_or_else(|| {
            EmulatorError::NotAllowed("the emulator session is not connected".to_owned())
        })?;
        let rotation = handle.current_rotation();
        let sdk = discovery::discover_sdk().ok_or(EmulatorError::SdkMissing)?;
        Ok((sdk.adb, serial, handle, rotation))
    }

    fn fill_screen(sdk: &AndroidSdkPaths, handle: &DeviceHandle) -> Option<ScreenSize> {
        if let Some(size) = handle.cached_screen() {
            return Some(size);
        }
        let size = adb_input::read_screen_size(&sdk.adb, &handle.serial).ok()?;
        handle.store_screen(size);
        Some(size)
    }

    fn prune_managed(&self, avd_by_serial: Option<&HashMap<String, String>>) {
        let removed = {
            let mut state = self.lock_state();
            prune_managed_state(&mut state, avd_by_serial)
        };
        for process in removed {
            device::terminate_managed(None, &process);
        }
    }

    fn reap_managed_mismatched(&self, serial: &str, avd: Option<&str>, is_emulator: bool) {
        let removed = {
            let mut state = self.lock_state();
            let keys: Vec<String> = state
                .managed
                .iter()
                .filter_map(|(key, process)| {
                    let guard = device::lock_process(process);
                    if guard.serial.as_deref() != Some(serial) {
                        return None;
                    }
                    let matches = is_emulator && avd == Some(guard.avd_name.as_str());
                    (!matches).then(|| key.clone())
                })
                .collect();
            keys.into_iter()
                .filter_map(|key| state.managed.remove(&key))
                .collect::<Vec<_>>()
        };
        for process in removed {
            device::terminate_managed(None, &process);
        }
    }

    fn managed_snapshot(&self) -> Vec<(String, Option<String>, String)> {
        self.prune_managed(None);
        let processes: Vec<(String, Arc<Mutex<ManagedProcess>>)> = {
            let state = self.lock_state();
            state
                .managed
                .iter()
                .map(|(avd, process)| (avd.clone(), Arc::clone(process)))
                .collect()
        };
        processes
            .into_iter()
            .filter_map(|(avd, process)| {
                let mut guard = device::lock_process(&process);
                (guard.is_alive() && guard.booted)
                    .then(|| (avd, guard.serial.clone(), guard.owner_worktree.clone()))
            })
            .collect()
    }

    fn take_managed(&self, serial: &str, avd: Option<&str>) -> Vec<Arc<Mutex<ManagedProcess>>> {
        self.prune_managed(None);
        let mut state = self.lock_state();
        let keys: Vec<String> = state
            .managed
            .iter()
            .filter_map(|(key, process)| {
                let guard = device::lock_process(process);
                let by_serial = guard.serial.as_deref() == Some(serial);
                let by_avd = avd.is_some_and(|value| guard.avd_name == value);
                (by_serial && by_avd).then(|| key.clone())
            })
            .collect();
        keys.into_iter()
            .filter_map(|key| state.managed.remove(&key))
            .collect()
    }

    fn resolve_target(
        &self,
        sdk: &AndroidSdkPaths,
        worktree_path: &str,
        device: Option<&str>,
    ) -> Result<ResolvedTarget, EmulatorError> {
        let all = device::list_adb_devices(sdk)?;
        let authorized: Vec<AdbDeviceRow> = all
            .iter()
            .filter(|row| row.state == "device")
            .cloned()
            .collect();
        let avd_names = device::running_avd_names(sdk, &authorized);
        self.prune_managed(Some(&avd_names));
        if let Some(target) = device.map(str::trim).filter(|value| !value.is_empty()) {
            if let Some(row) = authorized.iter().find(|row| row.serial == target) {
                let avd_name = avd_names.get(&row.serial).cloned();
                let device_name = avd_name
                    .clone()
                    .or_else(|| row.model.clone())
                    .unwrap_or_else(|| row.serial.clone());
                return Ok(ResolvedTarget {
                    serial: row.serial.clone(),
                    avd_name,
                    device_name,
                    is_emulator: row.is_emulator,
                    booted_now: false,
                });
            }
            if let Some((serial, avd)) = avd_names.iter().find(|(_, name)| name.as_str() == target)
            {
                return Ok(ResolvedTarget {
                    serial: serial.clone(),
                    avd_name: Some(avd.clone()),
                    device_name: avd.clone(),
                    is_emulator: true,
                    booted_now: false,
                });
            }
            if let Some(row) = all.iter().find(|row| row.serial == target) {
                return Err(EmulatorError::DeviceUnavailable {
                    serial: row.serial.clone(),
                    state: row.state.clone(),
                });
            }
            let avds = discovery::list_avds(sdk)?;
            if !avds.iter().any(|avd| avd == target) {
                return Err(EmulatorError::DeviceNotFound(target.to_owned()));
            }
            return self.boot_avd(sdk, target, worktree_path);
        }
        if let Some(row) = authorized
            .iter()
            .find(|row| row.is_emulator)
            .or_else(|| authorized.first())
        {
            let avd_name = avd_names.get(&row.serial).cloned();
            let device_name = avd_name
                .clone()
                .or_else(|| row.model.clone())
                .unwrap_or_else(|| row.serial.clone());
            return Ok(ResolvedTarget {
                serial: row.serial.clone(),
                avd_name,
                device_name,
                is_emulator: row.is_emulator,
                booted_now: false,
            });
        }
        let avds = discovery::list_avds(sdk)?;
        let Some(avd) = avds.first() else {
            return Err(EmulatorError::DeviceNotFound(
                "no Android device or AVD is available".to_owned(),
            ));
        };
        self.boot_avd(sdk, avd, worktree_path)
    }

    fn boot_avd(
        &self,
        sdk: &AndroidSdkPaths,
        avd: &str,
        worktree_path: &str,
    ) -> Result<ResolvedTarget, EmulatorError> {
        if sdk.emulator.is_none() {
            return Err(EmulatorError::EmulatorMissing);
        }
        let gate = self.gate(&format!("boot:{avd}"));
        let _guard = gate.lock().unwrap_or_else(PoisonError::into_inner);
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EmulatorError::NotAllowed("Lynx is closing".to_owned()));
        }
        let all = device::list_adb_devices(sdk)?;
        let authorized: Vec<AdbDeviceRow> = all
            .iter()
            .filter(|row| row.state == "device")
            .cloned()
            .collect();
        if let Some(serial) = device::find_running_avd(sdk, &authorized, avd) {
            return Ok(ResolvedTarget {
                serial,
                avd_name: Some(avd.to_owned()),
                device_name: avd.to_owned(),
                is_emulator: true,
                booted_now: false,
            });
        }
        let known: HashSet<String> = all.iter().map(|row| row.serial.clone()).collect();
        let launcher = device::launch_avd(sdk, avd)?;
        let process = Arc::new(Mutex::new(ManagedProcess {
            avd_name: avd.to_owned(),
            owner_worktree: worktree_path.to_owned(),
            serial: None,
            child: Some(launcher.child),
            tail: launcher.tail,
            exit_failure: None,
            booted: false,
        }));
        {
            let mut state = self.lock_state();
            state.managed.insert(avd.to_owned(), Arc::clone(&process));
        }
        let timeout = boot_timeout();
        let poll_interval = boot_poll_interval();
        match device::wait_for_booted_serial(
            sdk,
            avd,
            &known,
            &process,
            timeout,
            poll_interval,
            &self.shutting_down,
        ) {
            Ok(serial) => {
                if self.shutting_down.load(Ordering::SeqCst) {
                    let removed = {
                        let mut state = self.lock_state();
                        state.managed.remove(avd)
                    };
                    if let Some(process) = removed {
                        device::terminate_managed(Some(&sdk.adb), &process);
                    }
                    return Err(EmulatorError::NotAllowed("Lynx is closing".to_owned()));
                }
                Ok(ResolvedTarget {
                    serial,
                    avd_name: Some(avd.to_owned()),
                    device_name: avd.to_owned(),
                    is_emulator: true,
                    booted_now: true,
                })
            }
            Err(error) => {
                let removed = {
                    let mut state = self.lock_state();
                    state.managed.remove(avd)
                };
                if let Some(process) = removed {
                    device::terminate_managed(Some(&sdk.adb), &process);
                }
                Err(error)
            }
        }
    }

    fn ensure_device(
        &self,
        sdk: &AndroidSdkPaths,
        resolved: &ResolvedTarget,
        _worktree_path: &str,
    ) -> Result<Arc<DeviceHandle>, EmulatorError> {
        {
            let state = self.lock_state();
            if let Some(handle) = state.devices.get(&resolved.serial) {
                if !handle_matches(handle, resolved) {
                    return Err(EmulatorError::NotAllowed(format!(
                        "{} now identifies a different Android device",
                        resolved.serial
                    )));
                }
                return Ok(Arc::clone(handle));
            }
        }
        let gate = self.gate(&format!("attach:{}", resolved.serial));
        let _guard = gate.lock().unwrap_or_else(PoisonError::into_inner);
        {
            let state = self.lock_state();
            if let Some(handle) = state.devices.get(&resolved.serial) {
                if !handle_matches(handle, resolved) {
                    return Err(EmulatorError::NotAllowed(format!(
                        "{} now identifies a different Android device",
                        resolved.serial
                    )));
                }
                return Ok(Arc::clone(handle));
            }
        }
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EmulatorError::NotAllowed("Lynx is closing".to_owned()));
        }
        self.reap_managed_mismatched(
            &resolved.serial,
            resolved.avd_name.as_deref(),
            resolved.is_emulator,
        );
        let stream = match Stream::start(sdk.adb.clone(), resolved.serial.clone()) {
            Ok(stream) => stream,
            Err(error) => {
                if resolved.booted_now {
                    let managed = self.take_managed(&resolved.serial, resolved.avd_name.as_deref());
                    for process in managed {
                        device::terminate_managed(Some(&sdk.adb), &process);
                    }
                }
                return Err(EmulatorError::Stream(error));
            }
        };
        let managed = self.managed_snapshot();
        let managed_info = managed.into_iter().find(|(avd, serial, _)| {
            resolved.is_emulator
                && resolved.avd_name.as_deref() == Some(avd.as_str())
                && serial.as_deref() == Some(resolved.serial.as_str())
        });
        let (avd_name, owner_worktree) = match managed_info {
            Some((avd, _, owner)) => (Some(avd), Some(owner)),
            None => (resolved.avd_name.clone(), None),
        };
        let handle = Arc::new(DeviceHandle {
            serial: resolved.serial.clone(),
            device_name: resolved.device_name.clone(),
            avd_name,
            is_emulator: resolved.is_emulator,
            started_by_lynx: owner_worktree.is_some(),
            owner_worktree,
            stream: Mutex::new(stream),
            visible_sessions: Mutex::new(HashSet::new()),
            screen: Mutex::new(None),
            rotation: Mutex::new(0),
            rotation_preference: Mutex::new(None),
        });
        let mut state = self.lock_state();
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EmulatorError::NotAllowed("Lynx is closing".to_owned()));
        }
        if let Some(existing) = state.devices.get(&resolved.serial) {
            if !handle_matches(existing, resolved) {
                return Err(EmulatorError::NotAllowed(format!(
                    "{} now identifies a different Android device",
                    resolved.serial
                )));
            }
            return Ok(Arc::clone(existing));
        }
        state
            .devices
            .insert(resolved.serial.clone(), Arc::clone(&handle));
        Ok(handle)
    }
}

fn validate_touch_points(points: &[EmulatorTouchPoint]) -> Result<(), EmulatorError> {
    for point in points {
        if !point.x.is_finite()
            || !point.y.is_finite()
            || !(0.0..=1.0).contains(&point.x)
            || !(0.0..=1.0).contains(&point.y)
        {
            return Err(EmulatorError::InvalidInput(
                "touch coordinates must be normalized between 0 and 1".to_owned(),
            ));
        }
    }
    Ok(())
}

fn send_adb_touch_commands(
    adb: &std::path::Path,
    serial: &str,
    commands: &[adb_input::GestureCommand],
    handle: &DeviceHandle,
    rotation: u32,
) -> Result<(), EmulatorError> {
    for command in commands {
        adb_input::send_gesture_command(adb, serial, command, &handle.screen, rotation)?;
    }
    Ok(())
}

fn unavailable_device_error(state: &str) -> String {
    match state {
        "unauthorized" => "This Android device is unauthorized. Unlock it and accept the USB debugging prompt to allow access.".to_owned(),
        "offline" => "This Android device is offline in adb. Reconnect it or restart adb and try again.".to_owned(),
        "no permissions" => "This Android device has no USB access permissions. Check the system udev rules or adb permissions.".to_owned(),
        other => format!(
            "This Android device is {other} in adb and cannot be opened until it is ready."
        ),
    }
}

fn handle_matches(handle: &DeviceHandle, resolved: &ResolvedTarget) -> bool {
    if handle.is_emulator != resolved.is_emulator {
        return false;
    }
    match resolved.avd_name.as_deref() {
        Some(avd) => handle.avd_name.as_deref() == Some(avd),
        None => true,
    }
}

fn prune_managed_state(
    state: &mut State,
    avd_by_serial: Option<&HashMap<String, String>>,
) -> Vec<Arc<Mutex<ManagedProcess>>> {
    let keys: Vec<String> = state.managed.keys().cloned().collect();
    let mut removed = Vec::new();
    for key in keys {
        let Some(process) = state.managed.get(&key).cloned() else {
            continue;
        };
        let should_remove = {
            let mut guard = device::lock_process(&process);
            let alive = guard.is_alive();
            let mut remove = !alive && guard.booted;
            if !remove
                && let (Some(map), Some(serial)) = (avd_by_serial, guard.serial.as_deref())
                && let Some(actual) = map.get(serial)
                && actual != &guard.avd_name
            {
                remove = true;
            }
            remove
        };
        if should_remove && let Some(process) = state.managed.remove(&key) {
            removed.push(process);
        }
    }
    removed
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DeviceConnection {
    transport_id: Option<String>,
}

fn current_device_connection(serial: &str) -> Result<Option<DeviceConnection>, EmulatorError> {
    let sdk = discovery::discover_sdk().ok_or(EmulatorError::SdkMissing)?;
    let output = process::run_adb(
        &sdk.adb,
        &["devices", "-l"],
        process::TIMEOUT_QUERY,
        "adb devices",
    )?;
    process::ensure_adb_ok(&output, "adb devices")?;
    Ok(parse_device_connection(
        &String::from_utf8_lossy(&output.stdout),
        serial,
    ))
}

fn parse_device_connection(stdout: &str, serial: &str) -> Option<DeviceConnection> {
    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty() || line == "List of devices attached" || line.starts_with('*') {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.first().copied() != Some(serial) {
            continue;
        }
        let state = match (tokens.get(1), tokens.get(2)) {
            (Some(first), Some(second)) if *first == "no" && *second == "permissions" => {
                "no permissions"
            }
            (Some(first), _) => *first,
            _ => "unknown",
        };
        if state != "device" {
            return None;
        }
        let transport_id = tokens.iter().skip(2).find_map(|token| {
            token
                .strip_prefix("transport_id:")
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        });
        return Some(DeviceConnection { transport_id });
    }
    None
}

fn link_session_matches(session: &SessionRecord, record: &LinkRecord, worktree_path: &str) -> bool {
    session.owner_session.is_none()
        && matches!(
            session.session.state,
            EmulatorSessionState::Connected | EmulatorSessionState::Suspended
        )
        && links::same_worktree(&record.worktree_path, worktree_path)
        && links::same_worktree(&session.session.worktree_path, worktree_path)
        && record.device_id == session.session.device_id
        && record.device_name == session.session.device_name
        && record.avd_name == session.avd_name
        && record.managed == session.session.managed
        && record.transport_id == session.transport_id
}

fn link_member_matches(
    members: &[TeamMember],
    owners: &SessionOwners,
    record: &LinkRecord,
    worktree_path: &str,
) -> bool {
    let Some(member) = members.iter().find(|member| member.id == record.member_id) else {
        return false;
    };
    if member.kind != TeamMemberKind::Agent
        || member.harness.is_none()
        || !links::same_worktree(&member.worktree, worktree_path)
        || member.session_id.as_deref().map(str::trim) != Some(record.member_session_id.as_str())
    {
        return false;
    }
    let member_session = record.member_session_id.as_str();
    if member_session.is_empty()
        || member_session.starts_with("bot:")
        || member_session.starts_with("channel:")
    {
        return false;
    }
    matches!(
        owners.get(member_session),
        Some(PageOwner::Workspace { worktree_path: owner })
            if links::same_worktree(&owner, worktree_path)
    )
}

fn session_record_identity_matches(first: &SessionRecord, second: &SessionRecord) -> bool {
    first.owner_session == second.owner_session
        && first.avd_name == second.avd_name
        && first.session.worktree_path == second.session.worktree_path
        && first.session.device_id == second.session.device_id
        && first.session.device_name == second.session.device_name
        && first.session.managed == second.session.managed
        && first.transport_id == second.transport_id
}

impl Default for EmulatorService {
    fn default() -> Self {
        Self::new()
    }
}

fn find_existing_session(
    state: &State,
    worktree_path: &str,
    owner_session: Option<&str>,
    device: Option<&str>,
) -> Option<SessionRecord> {
    state
        .sessions
        .values()
        .filter(|record| {
            record.session.worktree_path == worktree_path
                && record.owner_session.as_deref() == owner_session
                && match device {
                    None => true,
                    Some(target) => {
                        record.session.device_id == target
                            || record.avd_name.as_deref() == Some(target)
                    }
                }
        })
        .min_by(|left, right| left.session.id.cmp(&right.session.id))
        .cloned()
}

fn is_attached_state(state: EmulatorSessionState) -> bool {
    matches!(
        state,
        EmulatorSessionState::Connected
            | EmulatorSessionState::Suspended
            | EmulatorSessionState::Starting
            | EmulatorSessionState::Booting
    )
}

fn adb_rotation(rotation: u32) -> Result<u32, EmulatorError> {
    match rotation {
        0 | 90 | 180 | 270 => Ok(rotation),
        other => Err(EmulatorError::InvalidArgument(format!(
            "rotation must be 0, 90, 180 or 270, not {other}"
        ))),
    }
}

fn boot_timeout() -> Duration {
    let millis = std::env::var("LYNX_EMULATOR_BOOT_TIMEOUT_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(180_000);
    Duration::from_millis(millis)
}

fn boot_poll_interval() -> Duration {
    let millis = std::env::var("LYNX_EMULATOR_BOOT_POLL_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(1_000);
    Duration::from_millis(millis.min(5_000))
}
