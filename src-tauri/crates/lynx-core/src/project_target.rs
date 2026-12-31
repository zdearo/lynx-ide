//! Where one delegation asks to run.

use serde::Deserialize;

/// Placement requested for one delegation. A host and checkout are never matched by display name.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectTarget {
    pub project_id: String,
    pub worktree: Option<String>,
    pub host_id: Option<String>,
}
