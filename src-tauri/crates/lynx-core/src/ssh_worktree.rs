//! How a worktree on an SSH host is named everywhere a path would be.

use uuid::Uuid;

pub const WORKTREE_PREFIX: &str = "lynx-ssh://";

pub fn worktree_id_for_key(key: &str) -> Result<Option<&str>, String> {
    if !key.starts_with("lynx-ssh:") {
        return Ok(None);
    }
    key.strip_prefix(WORKTREE_PREFIX)
        .filter(|id| Uuid::parse_str(id).is_ok_and(|parsed| parsed.to_string() == *id))
        .map(Some)
        .ok_or_else(|| "The SSH worktree identifier is invalid".to_owned())
}
