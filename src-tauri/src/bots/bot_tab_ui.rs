//! The person's actions on a bot thread's browser tab, as the panel asks for them. Nothing here is registered
//! with IPC: the commands come with the integration window, and they call these functions. Each action is the
//! person's own press; the bot has no way to make one, and every one is checked by the route under the same
//! locks as a call.

// The panel's commands are not registered with IPC yet; the integration window registers them.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the panel's commands are not registered with IPC yet"
    )
)]

use crate::unix_secs::UnixSecs;
use std::path::Path;

use lynx_browser_protocol::message::PageId;

use super::bot_browser_pause::{Origin, Stage};
use super::bot_tab_route::{self as route, PersonRequest, RouteError};
use crate::browser::{BrowserService, PageOwner};

/// What the panel shows of a thread's tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabView {
    /// The tab this thread uses, if it has one.
    pub tab: Option<PageId>,
    /// Where the thread's pause stands, when there is one.
    pub stage: Option<Stage>,
    /// The host the pause began on, when there is one. Never a path or a query.
    pub host: Option<String>,
    /// Actions whose result is unknown or still pending: the person says what happened to each.
    pub unknown: Vec<String>,
    /// The bot's tabs no thread has linked yet, which the person may authorize for this thread.
    pub candidates: Vec<PageId>,
}

/// What the person asks the thread's browser work to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    Resume,
    LinkNewTab {
        page: PageId,
    },
    Discard,
    /// Lets this thread use one of the bot's free tabs, while no call runs on it.
    AuthorizeTab {
        page: PageId,
    },
    /// Says what happened to an action whose result was unknown.
    SettleUnknown {
        call_id: String,
        happened: bool,
    },
}

/// What the panel shows after an action: the text the bot reads, where there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiOutcome {
    pub note_for_bot: Option<String>,
}

/// The panel's view of a thread's tab, read from the browser and the thread's files.
pub fn tab_view(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    now: UnixSecs,
) -> Result<TabView, RouteError> {
    let pause = route::read_state(service, bots_dir, origin, now)?;
    let owner = PageOwner::Bot {
        id: origin.bot.clone(),
    };
    Ok(TabView {
        tab: route::tab_for_thread(service, origin),
        stage: pause.as_ref().map(|checkpoint| checkpoint.stage),
        host: pause.as_ref().map(|checkpoint| checkpoint.host.clone()),
        unknown: route::unfinished_effects(bots_dir, origin)?,
        candidates: service.unlinked_pages(&owner),
    })
}

/// Applies the person's action. The note of a resume is what the bot reads next; nothing is sent again.
pub fn act(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    action: UiAction,
    now: UnixSecs,
) -> Result<UiOutcome, RouteError> {
    match action {
        UiAction::Resume => resumed(service, bots_dir, origin, PersonRequest::Resume, now),
        UiAction::LinkNewTab { page } => resumed(
            service,
            bots_dir,
            origin,
            PersonRequest::LinkNewTab { page },
            now,
        ),
        UiAction::Discard => resumed(service, bots_dir, origin, PersonRequest::Discard, now),
        UiAction::AuthorizeTab { page } => {
            route::authorize_tab(service, page, origin)?;
            Ok(UiOutcome { note_for_bot: None })
        }
        UiAction::SettleUnknown { call_id, happened } => {
            route::settle_effect(bots_dir, origin, &call_id, happened)?;
            Ok(UiOutcome { note_for_bot: None })
        }
    }
}

fn resumed(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    request: PersonRequest,
    now: UnixSecs,
) -> Result<UiOutcome, RouteError> {
    let (checkpoint, outcome) = route::person_acts(service, bots_dir, origin, request, now)?;
    Ok(UiOutcome {
        note_for_bot: Some(route::note_for_bot(&outcome, &checkpoint)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::bot_folder::BotFolder;
    use crate::bots::bot_thread;
    use crate::browser::{BrowserEvents, BrowserState, Frame, FrameSink};
    use std::sync::Arc;

    struct Quiet;

    impl BrowserEvents for Quiet {
        fn state_changed(&self, _state: &BrowserState) {}
    }

    impl FrameSink for Quiet {
        fn frame(&self, _page: PageId, _frame: Frame) {}
    }

    const URL: &str = "https://example.com/private?token=secret";

    fn setup() -> (
        tempfile::TempDir,
        std::path::PathBuf,
        BrowserService,
        Origin,
    ) {
        let root = tempfile::tempdir().unwrap();
        let bots = root.path().join("bots");
        BotFolder::open(&bots, "ada").unwrap();
        let thread = bot_thread::create(&bots.join("ada")).unwrap().id;
        let service =
            BrowserService::new(root.path().to_path_buf(), Arc::new(Quiet), Arc::new(Quiet));
        (root, bots, service, Origin::new("ada", &thread).unwrap())
    }

    fn bot_tab(service: &BrowserService) -> PageId {
        let page = service.put_test_page(
            PageOwner::Bot {
                id: "ada".to_owned(),
            },
            URL,
        );
        service.assign_agent_page(page).unwrap();
        page
    }

    #[test]
    fn the_panel_sees_the_tab_the_thread_uses_and_the_free_tabs_it_may_be_given() {
        let (_root, bots, service, origin) = setup();
        let agent = bot_tab(&service);
        route::link(&service, agent, &origin).unwrap();
        let free = service.put_test_page(
            PageOwner::Bot {
                id: "ada".to_owned(),
            },
            "https://example.org/",
        );

        let view = tab_view(&service, &bots, &origin, UnixSecs::new(1)).unwrap();
        assert_eq!(view.tab, Some(agent));
        assert_eq!(view.stage, None);
        assert_eq!(
            view.candidates,
            vec![free],
            "the linked tab is not offered again"
        );
        assert!(view.host.is_none() && view.unknown.is_empty());
    }

    #[test]
    fn the_person_can_discard_the_work_and_the_bot_is_told_not_to_continue() {
        let (_root, bots, service, origin) = setup();
        let page = bot_tab(&service);
        route::link(&service, page, &origin).unwrap();
        service.take_control(page).unwrap();
        route::open_pause(
            &service,
            &bots,
            &origin,
            page,
            "pause-1",
            &[],
            UnixSecs::new(5),
        )
        .unwrap();
        service.hand_back(page).unwrap();
        route::bot_read(&service, &bots, &origin, UnixSecs::new(6)).unwrap();

        let note = act(
            &service,
            &bots,
            &origin,
            UiAction::Discard,
            UnixSecs::new(7),
        )
        .unwrap()
        .note_for_bot
        .unwrap();
        assert!(note.contains("Do not continue"), "{note}");
        let linked_again = act(
            &service,
            &bots,
            &origin,
            UiAction::LinkNewTab { page },
            UnixSecs::new(8),
        );
        assert!(
            linked_again.is_err(),
            "a discarded work does not come back by linking a tab"
        );
    }

    #[test]
    fn the_person_authorizes_a_free_tab_and_the_thread_uses_it() {
        let (_root, bots, service, origin) = setup();
        let free = service.put_test_page(
            PageOwner::Bot {
                id: "ada".to_owned(),
            },
            "https://example.org/",
        );
        act(
            &service,
            &bots,
            &origin,
            UiAction::AuthorizeTab { page: free },
            UnixSecs::new(2),
        )
        .unwrap();
        assert_eq!(route::tab_for_thread(&service, &origin), Some(free));
    }

    #[test]
    fn the_person_settles_an_unknown_action_and_the_panel_stops_showing_it() {
        let (_root, bots, service, origin) = setup();
        // The ledger is written by the route's own call; here the unknown result is written directly.
        let mut ledger = crate::bots::bot_tab_effects::read(&bots, &origin).unwrap();
        ledger.begin("call-1", "browser_click").unwrap();
        ledger.finish("call-1", crate::bots::bot_tab_effects::Outcome::Unknown);
        crate::bots::bot_tab_effects::write(&bots, &origin, &ledger).unwrap();
        assert_eq!(
            tab_view(&service, &bots, &origin, UnixSecs::new(3))
                .unwrap()
                .unknown,
            vec!["call-1".to_owned()]
        );

        act(
            &service,
            &bots,
            &origin,
            UiAction::SettleUnknown {
                call_id: "call-1".to_owned(),
                happened: false,
            },
            UnixSecs::new(4),
        )
        .unwrap();
        assert!(
            tab_view(&service, &bots, &origin, UnixSecs::new(5))
                .unwrap()
                .unknown
                .is_empty()
        );
    }

    #[test]
    fn a_resume_gives_the_bot_a_note_that_says_what_is_unknown_and_not_what_was_typed() {
        let (_root, bots, service, origin) = setup();
        let page = bot_tab(&service);
        route::link(&service, page, &origin).unwrap();
        service.take_control(page).unwrap();
        route::open_pause(
            &service,
            &bots,
            &origin,
            page,
            "pause-1",
            &["call-1".to_owned()],
            UnixSecs::new(5),
        )
        .unwrap();
        service.hand_back(page).unwrap();
        route::bot_read(&service, &bots, &origin, UnixSecs::new(6)).unwrap();

        let outcome = act(&service, &bots, &origin, UiAction::Resume, UnixSecs::new(7)).unwrap();
        let note = outcome.note_for_bot.expect("a resume has a note");
        assert!(
            note.contains("call-1") && note.contains("do not send them again"),
            "{note}"
        );
        assert!(!note.contains("secret"), "{note}");
    }
}
