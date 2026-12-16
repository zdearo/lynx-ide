//! Manual Android emulator links set on the Team canvas. An edge between a local agent member and
//! an emulator session grants that member Use access to that exact session and device identity.

use crate::browser::{PageOwner, SessionOwners};
use crate::emulator::error::EmulatorError;
use crate::emulator::types::EmulatorLink;
use crate::team::team_model::{TeamMember, TeamMemberKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinkRecord {
    pub session_id: String,
    pub member_id: String,
    pub member_session_id: String,
    pub worktree_path: String,
    pub device_id: String,
    pub device_name: String,
    pub avd_name: Option<String>,
    pub managed: bool,
    /// adb's transport id for the current physical or emulator connection, when adb reports one.
    pub transport_id: Option<String>,
}

impl LinkRecord {
    pub fn public(&self) -> EmulatorLink {
        EmulatorLink {
            session_id: self.session_id.clone(),
            member_id: self.member_id.clone(),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct LinkRegistry {
    records: Vec<LinkRecord>,
}

impl LinkRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn records(&self) -> &[LinkRecord] {
        &self.records
    }

    pub fn set(&mut self, record: LinkRecord) {
        self.records.retain(|existing| {
            !(existing.session_id == record.session_id && existing.member_id == record.member_id)
        });
        self.records.push(record);
        self.records.sort_by(|left, right| {
            left.session_id
                .cmp(&right.session_id)
                .then_with(|| left.member_id.cmp(&right.member_id))
        });
    }

    pub fn remove(&mut self, session_id: &str, member_id: &str) -> bool {
        let before = self.records.len();
        self.records
            .retain(|record| !(record.session_id == session_id && record.member_id == member_id));
        self.records.len() != before
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.records
            .retain(|record| record.session_id != session_id);
    }

    pub fn clear(&mut self) {
        self.records.clear();
    }

    pub fn replace(&mut self, records: Vec<LinkRecord>) {
        self.records = records;
    }
}

pub(crate) fn same_worktree(first: &str, second: &str) -> bool {
    if first == second {
        return true;
    }
    matches!(
        (std::fs::canonicalize(first), std::fs::canonicalize(second)),
        (Ok(first), Ok(second)) if first == second
    )
}

pub(crate) fn validate_local_worktree(worktree_path: &str) -> Result<(), EmulatorError> {
    let path = worktree_path.trim();
    if path.is_empty() {
        return Err(EmulatorError::InvalidArgument(
            "worktree path cannot be empty".to_owned(),
        ));
    }
    if path.starts_with("lynx-ssh:") {
        return Err(EmulatorError::NotAllowed(
            "Android emulator links are available only for local worktrees".to_owned(),
        ));
    }
    let canonical = std::fs::canonicalize(path).map_err(|_| {
        EmulatorError::InvalidArgument(format!(
            "the worktree folder {worktree_path} is not available on this computer"
        ))
    })?;
    if !canonical.is_dir() {
        return Err(EmulatorError::InvalidArgument(format!(
            "the worktree folder {worktree_path} is not a directory"
        )));
    }
    Ok(())
}

pub(crate) fn eligible_live_member(
    members: &[TeamMember],
    owners: &SessionOwners,
    worktree_path: &str,
    member_id: &str,
) -> Result<(TeamMember, String), EmulatorError> {
    let member_id = member_id.trim();
    if member_id.is_empty() {
        return Err(EmulatorError::InvalidArgument(
            "member id cannot be empty".to_owned(),
        ));
    }
    let member = members
        .iter()
        .find(|member| member.id == member_id)
        .cloned()
        .ok_or_else(|| EmulatorError::InvalidArgument("that member does not exist".to_owned()))?;
    if member.kind != TeamMemberKind::Agent || member.harness.is_none() {
        return Err(EmulatorError::NotAllowed(
            "only agent members with an agent session can use an Android emulator link".to_owned(),
        ));
    }
    if !same_worktree(&member.worktree, worktree_path) {
        return Err(EmulatorError::InvalidArgument(
            "that member is not in this worktree's team".to_owned(),
        ));
    }
    let session = member
        .session_id
        .as_deref()
        .map(str::trim)
        .filter(|session| !session.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            EmulatorError::NotAllowed(
                "that member has no live agent session to bind the emulator link to".to_owned(),
            )
        })?;
    if session.starts_with("bot:") || session.starts_with("channel:") {
        return Err(EmulatorError::NotAllowed(
            "bots cannot use an Android emulator link".to_owned(),
        ));
    }
    match owners.get(&session) {
        Some(PageOwner::Workspace {
            worktree_path: owner_worktree,
        }) if same_worktree(&owner_worktree, worktree_path) => {}
        Some(PageOwner::Workspace { .. }) => {
            return Err(EmulatorError::NotAllowed(
                "that agent's live session belongs to another worktree".to_owned(),
            ));
        }
        Some(PageOwner::Bot { .. }) => {
            return Err(EmulatorError::NotAllowed(
                "bots cannot use an Android emulator link".to_owned(),
            ));
        }
        Some(PageOwner::Personal) => {
            return Err(EmulatorError::NotAllowed(
                "Personal sessions cannot use an Android emulator link".to_owned(),
            ));
        }
        None => {
            return Err(EmulatorError::NotAllowed(
                "that member's agent session is not active; start it again before linking"
                    .to_owned(),
            ));
        }
    }
    Ok((member, session))
}
