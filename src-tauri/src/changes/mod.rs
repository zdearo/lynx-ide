pub mod change_tracker;
pub mod changes_commands;
pub use lynx_core::changes::turn_changes;

#[derive(serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LastCommitMessage {
    pub summary: String,
    pub description: String,
}
