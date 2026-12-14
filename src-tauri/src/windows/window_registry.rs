use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::window_error::WindowError;
use super::window_host::{NewWindowRequest, SharedWindowHost, WindowGeometry};
use super::window_labels::{MAIN_WINDOW_LABEL, is_app_window, new_work_window_label};
use super::window_models::{WindowClaim, WindowInfo, WindowSnapshot};
use super::window_ownership::resolve_claim_owner;
use super::window_ownership::{OwnershipContextSource, WindowOwnershipContext};
use super::window_store::{WindowRecord, WindowStore};

pub const WINDOW_READY_TIMEOUT: Duration = Duration::from_secs(20);
const DEFAULT_WINDOW_WIDTH: u32 = 1000;
const DEFAULT_WINDOW_HEIGHT: u32 = 700;
const MAX_CLAIM_ID_LEN: usize = 4096;

#[derive(Debug, Clone)]
struct WindowState {
    number: u32,
    parent: Option<String>,
    x: Option<i32>,
    y: Option<i32>,
    width: Option<u32>,
    height: Option<u32>,
}

#[derive(Debug, Clone)]
struct PendingTransfer {
    from: String,
    to: String,
    /// The exact owner row before the transfer started; `None` means ownership came from hierarchy.
    prior_exact_owner: Option<String>,
}

#[derive(Debug, Clone)]
struct State {
    windows: BTreeMap<String, WindowState>,
    claims: BTreeMap<WindowClaim, String>,
    ready: BTreeSet<String>,
    closing: BTreeSet<String>,
    pending: BTreeMap<WindowClaim, PendingTransfer>,
    unready: BTreeMap<String, Instant>,
    exit_preserve: bool,
    restored: bool,
}

#[derive(Debug)]
pub struct WindowOutcome {
    pub snapshot: WindowSnapshot,
    pub changed: bool,
}

pub struct WindowRegistry {
    store: WindowStore,
    host: SharedWindowHost,
    context_source: OwnershipContextSource,
    /// Serializes command operations but never event callbacks; the state lock is not held around host calls.
    operation: Mutex<()>,
    state: Mutex<State>,
}

impl WindowRegistry {
    pub fn new(
        store: WindowStore,
        host: SharedWindowHost,
        context_source: OwnershipContextSource,
    ) -> Result<Self, WindowError> {
        store.ensure_main()?;
        let loaded = store.load()?;

        let invalid: Vec<String> = loaded
            .records
            .iter()
            .filter(|record| record.label != MAIN_WINDOW_LABEL && !is_app_window(&record.label))
            .map(|record| record.label.clone())
            .collect();
        let (mut records, raw_claims) = if invalid.is_empty() {
            (loaded.records, loaded.claims)
        } else {
            for label in &invalid {
                store.close_window(label, MAIN_WINDOW_LABEL, &[])?;
            }
            let loaded = store.load()?;
            (loaded.records, loaded.claims)
        };

        let labels: HashSet<String> = records.iter().map(|record| record.label.clone()).collect();
        for record in &mut records {
            if record.label == MAIN_WINDOW_LABEL {
                record.parent_label = None;
                continue;
            }
            if let Some(parent) = &record.parent_label
                && (parent == &record.label || !is_app_window(parent) || !labels.contains(parent))
            {
                record.parent_label = None;
                store.set_parent(&record.label, None)?;
            }
        }

        let mut windows = BTreeMap::new();
        for record in records {
            windows.insert(
                record.label,
                WindowState {
                    number: record.number,
                    parent: record.parent_label,
                    x: record.x,
                    y: record.y,
                    width: record.width,
                    height: record.height,
                },
            );
        }
        if !windows.contains_key(MAIN_WINDOW_LABEL) {
            store.ensure_main()?;
            windows.insert(
                MAIN_WINDOW_LABEL.to_owned(),
                WindowState {
                    number: 1,
                    parent: None,
                    x: None,
                    y: None,
                    width: None,
                    height: None,
                },
            );
        }

        let mut claims = BTreeMap::new();
        for (claim, owner) in raw_claims {
            let owner = if windows.contains_key(&owner) {
                owner
            } else {
                MAIN_WINDOW_LABEL.to_owned()
            };
            claims.insert(claim, owner);
        }

        let mut ready = BTreeSet::new();
        ready.insert(MAIN_WINDOW_LABEL.to_owned());

        Ok(Self {
            store,
            host,
            context_source,
            operation: Mutex::new(()),
            state: Mutex::new(State {
                windows,
                claims,
                ready,
                closing: BTreeSet::new(),
                pending: BTreeMap::new(),
                unready: BTreeMap::new(),
                exit_preserve: false,
                restored: false,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_operation(&self) -> MutexGuard<'_, ()> {
        self.operation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn restore(&self, now: Instant) -> Result<bool, WindowError> {
        let _operation = self.lock_operation();
        let main_geometry = {
            let mut guard = self.lock();
            if guard.restored {
                return Ok(false);
            }
            guard.restored = true;
            guard.windows.get(MAIN_WINDOW_LABEL).map(geometry_of)
        };
        if let Some(geometry) = main_geometry {
            let has_geometry = geometry.x.is_some()
                || geometry.y.is_some()
                || geometry.width.is_some()
                || geometry.height.is_some();
            if has_geometry
                && let Err(error) = self.host.apply_geometry(MAIN_WINDOW_LABEL, geometry)
            {
                log::warn!("Could not restore the main window geometry: {error}");
            }
        }

        let mut labels: Vec<(u32, String)> = {
            let guard = self.lock();
            guard
                .windows
                .iter()
                .filter(|(label, _)| label.as_str() != MAIN_WINDOW_LABEL)
                .map(|(label, window)| (window.number, label.clone()))
                .collect()
        };
        labels.sort();

        let mut changed = false;
        for (_, label) in labels {
            let plan = {
                let guard = self.lock();
                guard
                    .windows
                    .get(&label)
                    .map(|window| (window.number, geometry_of(window)))
            };
            let Some((number, geometry)) = plan else {
                continue;
            };
            let request = NewWindowRequest {
                label: label.clone(),
                number,
                geometry,
            };
            match self.host.create(&request) {
                Ok(()) => {
                    let mut guard = self.lock();
                    if guard.windows.contains_key(&label) {
                        guard
                            .unready
                            .insert(label.clone(), now + WINDOW_READY_TIMEOUT);
                        changed = true;
                    } else {
                        drop(guard);
                        self.host.destroy(&label);
                    }
                }
                Err(error) => {
                    log::warn!("Could not restore window {label}: {error}");
                    let mut guard = self.lock();
                    if remove_window(&mut guard, &self.store, &label)? {
                        changed = true;
                    }
                    drop(guard);
                    self.host.destroy(&label);
                }
            }
        }
        Ok(changed)
    }

    pub fn snapshot(&self, caller: &str) -> Result<WindowSnapshot, WindowError> {
        let state = self.lock();
        validate_caller(&state, caller)?;
        Ok(snapshot_of(&state, caller))
    }

    /// The global broadcast carries no caller label, so the interface keeps its own identity.
    pub fn global_snapshot(&self) -> WindowSnapshot {
        let state = self.lock();
        snapshot_of(&state, "")
    }

    pub fn claim_owner(&self, claim: &WindowClaim) -> Option<String> {
        let state = self.lock();
        state.claims.get(claim).cloned()
    }

    pub fn resolved_claim_owner(&self, claim: &WindowClaim) -> String {
        let context = (self.context_source)();
        let state = self.lock();
        resolved_owner(&state, &context, claim)
    }

    pub fn owner_of_terminal(&self, session_id: &str) -> Option<String> {
        let context = (self.context_source)();
        let claim = WindowClaim {
            kind: super::window_models::WindowClaimKind::Terminal,
            id: session_id.to_owned(),
        };
        let state = self.lock();
        if !state.claims.contains_key(&claim) && !context.terminal_worktree.contains_key(session_id)
        {
            return None;
        }
        Some(resolve_claim_owner(
            &window_infos_of(&state),
            &context,
            &claim,
        ))
    }

    pub fn move_claim(
        &self,
        caller: &str,
        claim: WindowClaim,
        target_label: Option<String>,
        now: Instant,
    ) -> Result<WindowOutcome, WindowError> {
        validate_claim(&claim)?;
        let context = (self.context_source)();
        let _operation = self.lock_operation();
        match target_label {
            Some(target) => self.move_to_existing(caller, claim, target, &context, now),
            None => self.move_to_new(caller, claim, &context, now),
        }
    }

    fn move_to_existing(
        &self,
        caller: &str,
        claim: WindowClaim,
        target: String,
        context: &WindowOwnershipContext,
        now: Instant,
    ) -> Result<WindowOutcome, WindowError> {
        let mut guard = self.lock();
        let state = &mut *guard;
        validate_caller(state, caller)?;
        if state.exit_preserve {
            return Err(WindowError::InvalidArgument(
                "the app is exiting".to_owned(),
            ));
        }
        if state.closing.contains(caller) {
            return Err(WindowError::InvalidArgument(
                "this window is closing".to_owned(),
            ));
        }
        if !is_app_window(&target) {
            return Err(WindowError::InvalidArgument(format!(
                "not a trusted app window: {target}"
            )));
        }
        if !state.windows.contains_key(&target) || state.closing.contains(&target) {
            return Err(WindowError::WindowNotFound(target));
        }

        let resolved = resolved_owner(state, context, &claim);
        let exact_before = state.claims.get(&claim).cloned();
        let pending_before = state.pending.get(&claim).cloned();
        let authorized = caller == MAIN_WINDOW_LABEL
            || caller == resolved
            || pending_before
                .as_ref()
                .is_some_and(|pending| pending.from == caller || pending.to == caller);
        if !authorized {
            return Err(WindowError::Unauthorized(format!(
                "window {caller} does not own this claim"
            )));
        }

        if let Some(pending) = &pending_before {
            if target == pending.to {
                return Ok(WindowOutcome {
                    snapshot: snapshot_of(state, caller),
                    changed: false,
                });
            }
            if target == pending.from {
                let backup = (*state).clone();
                state.pending.remove(&claim);
                let restore_exact = pending.prior_exact_owner.is_some();
                if restore_exact {
                    state.claims.insert(claim.clone(), target.clone());
                } else {
                    state.claims.remove(&claim);
                }
                let persisted = if restore_exact {
                    self.store.set_claim_owner(&claim, &target)
                } else {
                    self.store.discard_claim(&claim)
                };
                if let Err(error) = persisted {
                    *state = backup;
                    return Err(error.into());
                }
                return Ok(WindowOutcome {
                    snapshot: snapshot_of(state, caller),
                    changed: true,
                });
            }
        }

        if pending_before.is_none() && target == resolved {
            return Ok(WindowOutcome {
                snapshot: snapshot_of(state, caller),
                changed: false,
            });
        }

        let origin = pending_before
            .as_ref()
            .map(|pending| pending.from.clone())
            .unwrap_or_else(|| resolved.clone());
        let prior_exact = pending_before
            .as_ref()
            .and_then(|pending| pending.prior_exact_owner.clone())
            .or(exact_before);
        let needs_pending = target != MAIN_WINDOW_LABEL && !state.ready.contains(&target);
        let backup = (*state).clone();
        if needs_pending {
            state.pending.insert(
                claim.clone(),
                PendingTransfer {
                    from: origin,
                    to: target.clone(),
                    prior_exact_owner: prior_exact,
                },
            );
            state.claims.remove(&claim);
            if !state.unready.contains_key(&target) {
                state
                    .unready
                    .insert(target.clone(), now + WINDOW_READY_TIMEOUT);
            }
            if let Err(error) = self.store.discard_claim(&claim) {
                *state = backup;
                return Err(error.into());
            }
        } else {
            state.pending.remove(&claim);
            state.claims.insert(claim.clone(), target.clone());
            if let Err(error) = self.store.set_claim_owner(&claim, &target) {
                *state = backup;
                return Err(error.into());
            }
        }
        Ok(WindowOutcome {
            snapshot: snapshot_of(state, caller),
            changed: true,
        })
    }

    fn move_to_new(
        &self,
        caller: &str,
        claim: WindowClaim,
        context: &WindowOwnershipContext,
        now: Instant,
    ) -> Result<WindowOutcome, WindowError> {
        let (label, number, record, geometry, origin, prior_exact) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            validate_caller(state, caller)?;
            if state.exit_preserve {
                return Err(WindowError::InvalidArgument(
                    "the app is exiting".to_owned(),
                ));
            }
            if state.closing.contains(caller) {
                return Err(WindowError::InvalidArgument(
                    "this window is closing".to_owned(),
                ));
            }
            let resolved = resolved_owner(state, context, &claim);
            let exact_before = state.claims.get(&claim).cloned();
            let pending_before = state.pending.get(&claim).cloned();
            let authorized = caller == MAIN_WINDOW_LABEL
                || caller == resolved
                || pending_before
                    .as_ref()
                    .is_some_and(|pending| pending.from == caller || pending.to == caller);
            if !authorized {
                return Err(WindowError::Unauthorized(format!(
                    "window {caller} does not own this claim"
                )));
            }
            let origin = pending_before
                .as_ref()
                .map(|pending| pending.from.clone())
                .unwrap_or(resolved);
            let prior_exact = pending_before
                .as_ref()
                .and_then(|pending| pending.prior_exact_owner.clone())
                .or(exact_before);
            let label = next_work_label(state);
            let number = next_window_number(state);
            let geometry = WindowGeometry {
                x: None,
                y: None,
                width: Some(DEFAULT_WINDOW_WIDTH),
                height: Some(DEFAULT_WINDOW_HEIGHT),
            };
            let record = WindowRecord {
                label: label.clone(),
                number,
                parent_label: Some(caller.to_owned()),
                x: geometry.x,
                y: geometry.y,
                width: geometry.width,
                height: geometry.height,
            };
            (label, number, record, geometry, origin, prior_exact)
        };

        let request = NewWindowRequest {
            label: label.clone(),
            number,
            geometry,
        };
        self.host.create(&request)?;

        let result = {
            let mut guard = self.lock();
            let state = &mut *guard;
            if let Err(error) = validate_caller(state, caller) {
                Err(error)
            } else if state.exit_preserve {
                Err(WindowError::InvalidArgument(
                    "the app is exiting".to_owned(),
                ))
            } else if state.closing.contains(caller) {
                Err(WindowError::InvalidArgument(
                    "this window is closing".to_owned(),
                ))
            } else if state.windows.contains_key(&label) {
                Err(WindowError::InvalidArgument(format!(
                    "window {label} already exists"
                )))
            } else {
                let backup = (*state).clone();
                state.windows.insert(
                    label.clone(),
                    WindowState {
                        number,
                        parent: Some(caller.to_owned()),
                        x: geometry.x,
                        y: geometry.y,
                        width: geometry.width,
                        height: geometry.height,
                    },
                );
                state.claims.remove(&claim);
                state.pending.insert(
                    claim.clone(),
                    PendingTransfer {
                        from: origin,
                        to: label.clone(),
                        prior_exact_owner: prior_exact,
                    },
                );
                state
                    .unready
                    .insert(label.clone(), now + WINDOW_READY_TIMEOUT);
                match self.store.create_window_pending(&record, &claim) {
                    Ok(()) => Ok(WindowOutcome {
                        snapshot: snapshot_of(state, caller),
                        changed: true,
                    }),
                    Err(error) => {
                        *state = backup;
                        Err(error.into())
                    }
                }
            }
        };
        match result {
            Ok(outcome) => Ok(outcome),
            Err(error) => {
                self.host.destroy(&label);
                Err(error)
            }
        }
    }

    pub fn focus(&self, caller: &str, label: &str) -> Result<(), WindowError> {
        {
            let state = self.lock();
            validate_caller(&state, caller)?;
            if !is_app_window(label) {
                return Err(WindowError::InvalidArgument(format!(
                    "not a trusted app window: {label}"
                )));
            }
            if !state.windows.contains_key(label) || state.closing.contains(label) {
                return Err(WindowError::WindowNotFound(label.to_owned()));
            }
        }
        self.host.focus(label)
    }

    pub fn ready(&self, caller: &str, label: &str) -> Result<WindowOutcome, WindowError> {
        let _operation = self.lock_operation();
        let mut guard = self.lock();
        let state = &mut *guard;
        validate_caller(state, caller)?;
        if caller != label {
            return Err(WindowError::Unauthorized(
                "a window can only confirm its own readiness".to_owned(),
            ));
        }
        if label == MAIN_WINDOW_LABEL {
            let changed = state.unready.remove(MAIN_WINDOW_LABEL).is_some();
            state.ready.insert(MAIN_WINDOW_LABEL.to_owned());
            return Ok(WindowOutcome {
                snapshot: snapshot_of(state, caller),
                changed,
            });
        }
        if !state.windows.contains_key(label) {
            return Err(WindowError::WindowNotFound(label.to_owned()));
        }
        if state.closing.contains(label) {
            return Err(WindowError::InvalidArgument(
                "this window is closing".to_owned(),
            ));
        }
        let was_ready = state.ready.contains(label);
        let had_deadline = state.unready.remove(label).is_some();
        let pending: Vec<(WindowClaim, PendingTransfer)> = state
            .pending
            .iter()
            .filter(|(_, transfer)| transfer.to == label)
            .map(|(claim, transfer)| (claim.clone(), transfer.clone()))
            .collect();
        let claims: Vec<WindowClaim> = pending.iter().map(|(claim, _)| claim.clone()).collect();
        let backup = (*state).clone();
        for claim in &claims {
            state.pending.remove(claim);
            state.claims.insert(claim.clone(), label.to_owned());
        }
        if !claims.is_empty()
            && let Err(error) = self.store.set_claims_owner(&claims, label)
        {
            *state = backup;
            return Err(error.into());
        }
        state.ready.insert(label.to_owned());
        let changed = !was_ready || had_deadline || !claims.is_empty();
        Ok(WindowOutcome {
            snapshot: snapshot_of(state, caller),
            changed,
        })
    }

    pub fn release(&self, caller: &str, label: &str) -> Result<WindowOutcome, WindowError> {
        let _operation = self.lock_operation();
        let mut guard = self.lock();
        let state = &mut *guard;
        validate_caller(state, caller)?;
        if caller != label {
            return Err(WindowError::Unauthorized(
                "a window can only release itself".to_owned(),
            ));
        }
        if label == MAIN_WINDOW_LABEL {
            return Err(WindowError::InvalidArgument(
                "the main window cannot be released".to_owned(),
            ));
        }
        if !state.windows.contains_key(label) {
            return Err(WindowError::WindowNotFound(label.to_owned()));
        }
        if state.closing.contains(label) {
            return Ok(WindowOutcome {
                snapshot: snapshot_of(state, caller),
                changed: false,
            });
        }
        let changed = release_window(state, &self.store, label)?;
        Ok(WindowOutcome {
            snapshot: snapshot_of(state, caller),
            changed,
        })
    }

    pub fn expire_due(&self, now: Instant) -> Result<Vec<String>, WindowError> {
        let _operation = self.lock_operation();
        let mut closed = Vec::new();
        let mut failure = None;
        {
            let mut guard = self.lock();
            if guard.exit_preserve {
                guard.unready.clear();
                return Ok(closed);
            }
            let mut due: Vec<String> = guard
                .unready
                .iter()
                .filter(|(_, deadline)| **deadline <= now)
                .map(|(label, _)| label.clone())
                .collect();
            due.sort();
            for label in due {
                if !guard.windows.contains_key(&label)
                    || guard.ready.contains(&label)
                    || guard.closing.contains(&label)
                {
                    guard.unready.remove(&label);
                    continue;
                }
                let backup = (*guard).clone();
                match remove_window(&mut guard, &self.store, &label) {
                    Ok(removed) => {
                        if removed {
                            closed.push(label);
                        }
                    }
                    Err(error) => {
                        *guard = backup;
                        failure = Some(error);
                        break;
                    }
                }
            }
        }
        for label in &closed {
            self.host.destroy(label);
        }
        if let Some(error) = failure {
            return Err(error);
        }
        Ok(closed)
    }

    pub fn window_closed(&self, label: &str) -> Result<bool, WindowError> {
        if !is_app_window(label) {
            return Ok(false);
        }
        let mut guard = self.lock();
        if label == MAIN_WINDOW_LABEL {
            guard.exit_preserve = true;
            return Ok(false);
        }
        if guard.exit_preserve {
            guard.ready.remove(label);
            guard.unready.remove(label);
            guard.closing.remove(label);
            guard.windows.remove(label);
            guard
                .pending
                .retain(|_, transfer| transfer.to != label && transfer.from != label);
            guard.claims.retain(|_, owner| owner != label);
            return Ok(false);
        }
        if !guard.windows.contains_key(label) {
            return Ok(false);
        }
        remove_window(&mut guard, &self.store, label)
    }

    pub fn mark_exiting(&self) {
        self.lock().exit_preserve = true;
    }

    pub fn update_position(&self, label: &str, x: i32, y: i32) -> Result<(), WindowError> {
        if !is_app_window(label) {
            return Ok(());
        }
        {
            let mut state = self.lock();
            let Some(window) = state.windows.get_mut(label) else {
                return Ok(());
            };
            if window.x == Some(x) && window.y == Some(y) {
                return Ok(());
            }
            window.x = Some(x);
            window.y = Some(y);
        }
        self.store.update_position(label, x, y)?;
        Ok(())
    }

    pub fn update_size(&self, label: &str, width: u32, height: u32) -> Result<(), WindowError> {
        if !is_app_window(label) || width == 0 || height == 0 {
            return Ok(());
        }
        {
            let mut state = self.lock();
            let Some(window) = state.windows.get_mut(label) else {
                return Ok(());
            };
            if window.width == Some(width) && window.height == Some(height) {
                return Ok(());
            }
            window.width = Some(width);
            window.height = Some(height);
        }
        self.store.update_size(label, width, height)?;
        Ok(())
    }

    pub fn unready_deadlines(&self) -> Vec<(String, Instant)> {
        let state = self.lock();
        state
            .unready
            .iter()
            .filter(|(label, _)| {
                state.windows.contains_key(*label)
                    && !state.ready.contains(*label)
                    && !state.closing.contains(*label)
            })
            .map(|(label, deadline)| (label.clone(), *deadline))
            .collect()
    }
}

fn geometry_of(window: &WindowState) -> WindowGeometry {
    WindowGeometry {
        x: window.x,
        y: window.y,
        width: window.width,
        height: window.height,
    }
}

fn validate_caller(state: &State, caller: &str) -> Result<(), WindowError> {
    if !is_app_window(caller) {
        return Err(WindowError::UntrustedWindow(caller.to_owned()));
    }
    if !state.windows.contains_key(caller) {
        return Err(WindowError::WindowNotFound(caller.to_owned()));
    }
    Ok(())
}

fn validate_claim(claim: &WindowClaim) -> Result<(), WindowError> {
    if claim.id.is_empty() {
        return Err(WindowError::InvalidClaim("claim id is empty".to_owned()));
    }
    if claim.id.len() > MAX_CLAIM_ID_LEN {
        return Err(WindowError::InvalidClaim("claim id is too long".to_owned()));
    }
    if claim.id.contains('\0') {
        return Err(WindowError::InvalidClaim(
            "claim id has a control character".to_owned(),
        ));
    }
    Ok(())
}

fn resolved_owner(state: &State, context: &WindowOwnershipContext, claim: &WindowClaim) -> String {
    resolve_claim_owner(&window_infos_of(state), context, claim)
}

fn next_work_label(state: &State) -> String {
    loop {
        let label = new_work_window_label();
        if !state.windows.contains_key(&label) {
            return label;
        }
    }
}

fn next_window_number(state: &State) -> u32 {
    let mut number = 2u32;
    while state.windows.values().any(|window| window.number == number) {
        number = number.saturating_add(1);
    }
    number
}

fn window_infos_of(state: &State) -> Vec<WindowInfo> {
    let mut windows: Vec<WindowInfo> = state
        .windows
        .iter()
        .map(|(window_label, window)| {
            let claims = state
                .claims
                .iter()
                .filter(|(_, owner)| owner.as_str() == window_label.as_str())
                .map(|(claim, _)| claim.clone())
                .collect();
            WindowInfo {
                label: window_label.clone(),
                number: window.number,
                claims,
            }
        })
        .collect();
    windows.sort_by(|a, b| a.number.cmp(&b.number).then_with(|| a.label.cmp(&b.label)));
    windows
}

fn snapshot_of(state: &State, label: &str) -> WindowSnapshot {
    WindowSnapshot {
        label: label.to_owned(),
        windows: window_infos_of(state),
    }
}

/// The parent window a closing window returns its claims to, or `main` if none is alive.
fn return_target_from(state: &State, label: &str) -> String {
    let mut current = label.to_owned();
    let mut seen = HashSet::new();
    loop {
        if !seen.insert(current.clone()) {
            return MAIN_WINDOW_LABEL.to_owned();
        }
        let Some(window) = state.windows.get(&current) else {
            return MAIN_WINDOW_LABEL.to_owned();
        };
        let Some(parent) = window.parent.clone() else {
            return MAIN_WINDOW_LABEL.to_owned();
        };
        if parent == current || !is_app_window(&parent) {
            return MAIN_WINDOW_LABEL.to_owned();
        }
        if parent == MAIN_WINDOW_LABEL {
            return parent;
        }
        if state.windows.contains_key(&parent) && !state.closing.contains(&parent) {
            return parent;
        }
        current = parent;
    }
}

fn alive_target(state: &State, candidate: &str, closing: &str) -> String {
    if candidate != closing
        && (candidate == MAIN_WINDOW_LABEL
            || (state.windows.contains_key(candidate) && !state.closing.contains(candidate)))
    {
        return candidate.to_owned();
    }
    if state.windows.contains_key(candidate) {
        return_target_from(state, candidate)
    } else {
        MAIN_WINDOW_LABEL.to_owned()
    }
}

fn remove_window(state: &mut State, store: &WindowStore, label: &str) -> Result<bool, WindowError> {
    if label == MAIN_WINDOW_LABEL || !state.windows.contains_key(label) {
        state.ready.remove(label);
        state.unready.remove(label);
        state.closing.remove(label);
        return Ok(false);
    }
    let return_target = return_target_from(state, label);
    let mut moves: Vec<(WindowClaim, String)> = Vec::new();
    let mut clear_pending: Vec<WindowClaim> = Vec::new();
    for (claim, transfer) in &state.pending {
        if transfer.to == label {
            if let Some(prior) = &transfer.prior_exact_owner {
                let target = if prior == label {
                    return_target.clone()
                } else {
                    alive_target(state, prior, label)
                };
                moves.push((claim.clone(), target));
            }
            clear_pending.push(claim.clone());
        }
    }
    for claim in &clear_pending {
        state.pending.remove(claim);
        state.claims.remove(claim);
    }
    for transfer in state.pending.values_mut() {
        if transfer.from == label {
            transfer.from = return_target.clone();
        }
        if transfer.prior_exact_owner.as_deref() == Some(label) {
            transfer.prior_exact_owner = Some(return_target.clone());
        }
    }

    store.close_window(label, &return_target, &moves)?;

    for (claim, target) in moves {
        state.claims.insert(claim, target);
    }
    for owner in state.claims.values_mut() {
        if owner == label {
            *owner = return_target.clone();
        }
    }
    for window in state.windows.values_mut() {
        if window.parent.as_deref() == Some(label) {
            window.parent = Some(return_target.clone());
        }
    }
    state.windows.remove(label);
    state.ready.remove(label);
    state.closing.remove(label);
    state.unready.remove(label);
    Ok(true)
}

fn release_window(
    state: &mut State,
    store: &WindowStore,
    label: &str,
) -> Result<bool, WindowError> {
    if label == MAIN_WINDOW_LABEL || !state.windows.contains_key(label) {
        return Ok(false);
    }
    if state.closing.contains(label) {
        return Ok(false);
    }
    let return_target = return_target_from(state, label);
    let mut moves: Vec<(WindowClaim, String)> = Vec::new();
    let mut clear_pending: Vec<WindowClaim> = Vec::new();
    for (claim, transfer) in &state.pending {
        if transfer.to == label {
            if let Some(prior) = &transfer.prior_exact_owner {
                let target = if prior == label {
                    return_target.clone()
                } else {
                    alive_target(state, prior, label)
                };
                moves.push((claim.clone(), target));
            }
            clear_pending.push(claim.clone());
        }
    }
    for claim in &clear_pending {
        state.pending.remove(claim);
        state.claims.remove(claim);
    }
    for transfer in state.pending.values_mut() {
        if transfer.from == label {
            transfer.from = return_target.clone();
        }
        if transfer.prior_exact_owner.as_deref() == Some(label) {
            transfer.prior_exact_owner = Some(return_target.clone());
        }
    }

    store.release_window_claims(label, &return_target, &moves)?;

    for (claim, target) in moves {
        state.claims.insert(claim, target);
    }
    for owner in state.claims.values_mut() {
        if owner == label {
            *owner = return_target.clone();
        }
    }
    state.closing.insert(label.to_owned());
    state.ready.remove(label);
    state.unready.remove(label);
    Ok(true)
}
