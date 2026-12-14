//! The commands of a person's recording on a tab they hold: start, stop, discard, the reviewed
//! Markdown, sharing the page with the agent, and saving the reviewed steps as a bot's skill. Each
//! call is the person's own action; nothing here runs on its own.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;

use crate::bots::bot_folder::BotsRoot;
use crate::bots::bot_skills::BotSkill;
use crate::error::{AppError, IpcError, IpcErrorKind};

use super::browser_error::BrowserError;
use super::browser_service::BrowserService;
use super::demonstration_skill::{SkillRequest, SkillSaveError, save_as_skill, skill_target};
use super::page_owner::PageOwner;

/// Where a person's recording of a tab stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RecordingStatus {
    Idle,
    Recording,
    Draft,
}

/// What the recording panel shows about a tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RecordingState {
    pub status: RecordingStatus,
    /// The steps of the last recording stopped, as Markdown for the person to review and edit.
    pub markdown: Option<String>,
    /// Whether the agent may read this tab now. It is false once the person typed, navigated or took
    /// the tab, until the agent navigates to a page of its own or the person shares the page.
    pub agent_reads_page: bool,
    /// The bot the tab belongs to, whose skills a draft from this tab goes to. None for a worktree tab.
    pub bot: Option<String>,
}

/// Reads the recording of a tab. Fails when the tab is gone.
#[tauri::command]
#[specta::specta]
pub async fn browser_page_recording_state(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
) -> Result<RecordingState, IpcError> {
    state_of(&service, page).ok_or_else(|| browser_error(BrowserError::NotRunning))
}

/// Starts recording what the person does on the tab they hold.
#[tauri::command]
#[specta::specta]
pub async fn browser_page_recording_start(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
) -> Result<(), IpcError> {
    service.start_recording(page).map_err(browser_error)
}

/// Stops the recording: its steps become the draft to review. Nothing is saved yet.
#[tauri::command]
#[specta::specta]
pub async fn browser_page_recording_stop(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
) -> Result<(), IpcError> {
    service.stop_recording(page).map_err(browser_error)
}

/// Drops the running recording and the draft. Nothing is kept.
#[tauri::command]
#[specta::specta]
pub async fn browser_page_recording_discard(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
) -> Result<(), IpcError> {
    service.discard_recording(page).map_err(browser_error)
}

/// The person shares the page with the agent, so it may read the page again. Only the person's own
/// action does this; nothing in the browser does it for them.
#[tauri::command]
#[specta::specta]
pub async fn browser_page_share(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
) -> Result<(), IpcError> {
    service.share_page(page).map_err(browser_error)
}

/// Saves the reviewed steps of this tab as a skill. The bot is the one the tab belongs to, or the one
/// the person chose for a worktree tab. Refuses to overwrite a skill of that name, and writes nothing
/// outside the bots folder.
#[tauri::command]
#[specta::specta]
pub async fn browser_page_recording_save_skill(
    bots: State<'_, Arc<BotsRoot>>,
    service: State<'_, Arc<BrowserService>>,
    page: u32,
    bot: Option<String>,
    name: String,
    description: String,
    body: String,
) -> Result<Vec<BotSkill>, IpcError> {
    let owner = service
        .owner_of(page)
        .ok_or_else(|| browser_error(BrowserError::NotRunning))?;
    // Only a stopped recording is kept: the steps the person reviewed, not whatever is still running.
    if service.draft_markdown(page).is_none() {
        return Err(IpcError {
            kind: IpcErrorKind::InvalidBot,
            message: "there is no stopped recording to save".to_owned(),
        });
    }
    let bot_id = skill_target(&owner, bot.as_deref()).map_err(skill_error)?;
    let request = SkillRequest {
        name,
        description,
        body,
    };
    let bots_dir = bots.0.clone();
    let saved =
        tauri::async_runtime::spawn_blocking(move || save_as_skill(&bots_dir, &bot_id, &request))
            .await;
    match saved {
        Ok(Ok(skills)) => Ok(skills),
        Ok(Err(error)) => Err(skill_error(error)),
        Err(error) => Err(IpcError::from(AppError::TaskFailed(error.to_string()))),
    }
}

fn state_of(service: &BrowserService, page: u32) -> Option<RecordingState> {
    let owner = service.owner_of(page)?;
    let markdown = service.draft_markdown(page);
    let status = if service.is_recording(page) {
        RecordingStatus::Recording
    } else if markdown.is_some() {
        RecordingStatus::Draft
    } else {
        RecordingStatus::Idle
    };
    let bot = match owner {
        PageOwner::Bot { id } => Some(id),
        PageOwner::Workspace { .. } | PageOwner::Personal => None,
    };
    Some(RecordingState {
        status,
        markdown,
        agent_reads_page: service.agent_may_read(page),
        bot,
    })
}

fn browser_error(error: BrowserError) -> IpcError {
    IpcError::from(AppError::from(error))
}

/// A skill refusal reaches the person with its reason. A bot that does not exist keeps the bot kind;
/// a failed write is a file-system error; the rest are about the skill's name, text or target.
fn skill_error(error: SkillSaveError) -> IpcError {
    match error {
        SkillSaveError::Bot(bot) => IpcError::from(AppError::from(bot)),
        SkillSaveError::Io(_) => IpcError {
            kind: IpcErrorKind::FileSystem,
            message: error.to_string(),
        },
        other => IpcError {
            kind: IpcErrorKind::InvalidBot,
            message: other.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::super::browser_state::BrowserState;
    use super::*;
    use crate::browser::browser_service::{BrowserEvents, Frame, FrameSink};
    use lynx_browser_protocol::message::{PageCommand, PageId};

    /// Nothing listens and nothing draws: the commands' state is read from the service alone.
    struct Quiet;

    impl BrowserEvents for Quiet {
        fn state_changed(&self, _state: &BrowserState) {}
    }

    impl FrameSink for Quiet {
        fn frame(&self, _page: PageId, _frame: Frame) {}
    }

    fn service() -> Arc<BrowserService> {
        Arc::new(BrowserService::new(
            std::env::temp_dir().join("lynx-recording-commands-test"),
            Arc::new(Quiet),
            Arc::new(Quiet),
        ))
    }

    #[test]
    fn a_worktree_tab_is_idle_and_names_no_bot_until_the_person_records() {
        let service = service();
        let page = service.put_test_page(
            PageOwner::Workspace {
                worktree_path: "/work/a".to_owned(),
            },
            "https://example.com/",
        );
        let state = state_of(&service, page).expect("the tab exists");
        assert_eq!(state.status, RecordingStatus::Idle);
        assert_eq!(state.bot, None);
        assert!(state.agent_reads_page);
    }

    #[test]
    fn a_stopped_recording_is_a_draft_that_names_the_bot_of_its_tab() {
        let service = service();
        let page = service.put_test_page(
            PageOwner::Bot {
                id: "ada".to_owned(),
            },
            "https://example.com/",
        );
        service.assign_agent_page(page).unwrap();
        service.take_control(page).unwrap();
        service.start_recording(page).unwrap();
        assert_eq!(
            state_of(&service, page).unwrap().status,
            RecordingStatus::Recording
        );

        service.stop_recording(page).unwrap();
        let state = state_of(&service, page).unwrap();
        assert_eq!(state.status, RecordingStatus::Draft);
        assert!(state.markdown.unwrap().contains("1. Open example.com"));
        assert_eq!(state.bot.as_deref(), Some("ada"));
    }

    #[test]
    fn what_the_person_typed_waits_for_sharing_and_sharing_is_an_explicit_action() {
        let service = service();
        let page = service.put_test_page(
            PageOwner::Bot {
                id: "ada".to_owned(),
            },
            "https://example.com/",
        );
        service.show_page(page).unwrap();
        // No engine runs here, so the text is not sent; it still counts as the person's.
        let _ = service.person_input(
            page,
            PageCommand::Text {
                text: "typed".to_owned(),
            },
        );
        assert!(!state_of(&service, page).unwrap().agent_reads_page);

        service.share_page(page).unwrap();
        assert!(state_of(&service, page).unwrap().agent_reads_page);
    }

    #[test]
    fn a_tab_that_is_gone_has_no_state() {
        let service = service();
        assert!(state_of(&service, 999).is_none());
    }
}
