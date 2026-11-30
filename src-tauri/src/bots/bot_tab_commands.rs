//! The commands of a bot thread's browser tab, for the bot panel: what the thread's tab is doing, and the
//! person's own choices on it. The panel names the bot and the thread; the origin is checked the way the
//! bots' folders check their ids. Every choice is checked by the route under the tab's lock, as a call is.

#![expect(
    dead_code,
    reason = "the bot tab panel commands are not registered with IPC yet"
)]

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use lynx_browser_protocol::message::PageId;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;

use super::bot_browser_pause::{Origin, Stage};
use super::bot_tab_route::RouteError;
use super::bot_tab_ui::{self as ui, TabView, UiAction, UiOutcome};
use crate::bots::bot_folder::BotsRoot;
use crate::browser::BrowserService;
use crate::error::{IpcError, IpcErrorKind};

/// What the panel shows of a bot thread's tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotTabView {
    /// The tab the thread uses, if it has one.
    pub tab: Option<u32>,
    /// Where the thread's pause stands, when there is one.
    pub stage: Option<Stage>,
    /// The host the pause began on, when there is one. Never a path or a query.
    pub host: Option<String>,
    /// Actions whose result is unknown: the person says what happened to each.
    pub unknown: Vec<String>,
    /// The bot's tabs no thread has linked yet, which the person may give to this thread.
    pub candidates: Vec<u32>,
}

/// The person's own choice on a bot thread's tab. The bot never sends one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BotTabChoice {
    Resume,
    LinkNewTab { page: u32 },
    Discard,
    AuthorizeTab { page: u32 },
    SettleUnknown { call_id: String, happened: bool },
}

/// What the panel shows after a choice: the text the bot reads next, where there is one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotTabOutcome {
    pub note_for_bot: Option<String>,
}

/// The tab view of a bot thread.
#[tauri::command]
#[specta::specta]
pub async fn bots_tab_view(
    root: State<'_, Arc<BotsRoot>>,
    service: State<'_, Arc<BrowserService>>,
    bot: String,
    thread: String,
) -> Result<BotTabView, IpcError> {
    let origin = origin_of(&bot, &thread)?;
    let view = ui::tab_view(service.inner(), &root.0, &origin, now()).map_err(route_error)?;
    Ok(view.into())
}

/// The person's choice on a bot thread's tab.
#[tauri::command]
#[specta::specta]
pub async fn bots_tab_act(
    root: State<'_, Arc<BotsRoot>>,
    service: State<'_, Arc<BrowserService>>,
    bot: String,
    thread: String,
    choice: BotTabChoice,
) -> Result<BotTabOutcome, IpcError> {
    let origin = origin_of(&bot, &thread)?;
    let outcome = ui::act(service.inner(), &root.0, &origin, action_of(choice), now())
        .map_err(route_error)?;
    Ok(outcome.into())
}

fn origin_of(bot: &str, thread: &str) -> Result<Origin, IpcError> {
    Origin::new(bot, thread).map_err(|_| IpcError {
        kind: IpcErrorKind::InvalidBot,
        message: "that bot thread is not one Lynx keeps".to_owned(),
    })
}

fn route_error(error: RouteError) -> IpcError {
    IpcError {
        kind: IpcErrorKind::InvalidBot,
        message: error.to_string(),
    }
}

fn action_of(choice: BotTabChoice) -> UiAction {
    match choice {
        BotTabChoice::Resume => UiAction::Resume,
        BotTabChoice::LinkNewTab { page } => UiAction::LinkNewTab {
            page: page as PageId,
        },
        BotTabChoice::Discard => UiAction::Discard,
        BotTabChoice::AuthorizeTab { page } => UiAction::AuthorizeTab {
            page: page as PageId,
        },
        BotTabChoice::SettleUnknown { call_id, happened } => {
            UiAction::SettleUnknown { call_id, happened }
        }
    }
}

fn now() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u32::try_from(elapsed.as_secs()).unwrap_or(u32::MAX)
        })
}

impl From<TabView> for BotTabView {
    fn from(view: TabView) -> Self {
        Self {
            tab: view.tab,
            stage: view.stage,
            host: view.host,
            unknown: view.unknown,
            candidates: view.candidates,
        }
    }
}

impl From<UiOutcome> for BotTabOutcome {
    fn from(outcome: UiOutcome) -> Self {
        Self {
            note_for_bot: outcome.note_for_bot,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_must_be_one_lynx_keeps_and_a_choice_maps_to_its_action() {
        assert!(origin_of("ada", "0123456789abcdef0123456789abcdef").is_ok());
        assert_eq!(
            origin_of("../ada", "0123456789abcdef0123456789abcdef")
                .unwrap_err()
                .kind,
            IpcErrorKind::InvalidBot
        );

        assert_eq!(action_of(BotTabChoice::Resume), UiAction::Resume);
        assert_eq!(action_of(BotTabChoice::Discard), UiAction::Discard);
        assert_eq!(
            action_of(BotTabChoice::LinkNewTab { page: 7 }),
            UiAction::LinkNewTab { page: 7 }
        );
        assert_eq!(
            action_of(BotTabChoice::SettleUnknown {
                call_id: "call-1".to_owned(),
                happened: true
            }),
            UiAction::SettleUnknown {
                call_id: "call-1".to_owned(),
                happened: true
            }
        );
    }

    #[test]
    fn a_route_refusal_reaches_the_panel_as_its_reason() {
        let error = route_error(RouteError::Busy);
        assert_eq!(error.kind, IpcErrorKind::InvalidBot);
        assert!(error.message.contains("running"), "{}", error.message);
    }
}
