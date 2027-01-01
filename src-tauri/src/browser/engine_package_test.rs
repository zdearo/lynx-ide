//! The installed package against the real app service. Ignored: it needs a served engine package.

use std::sync::Arc;
use std::time::Duration;

use lynx_browser_protocol::engine::engine_files::{EngineState, read_status};
use lynx_browser_protocol::engine::engine_installer::install;

// Needs a published package, such as the one `bun run browser:engine -- --bundle` makes, served
// over HTTP: `LYNX_ENGINE_MANIFEST_URL=http://127.0.0.1:8123/browser-engine-manifest-linux-x64.json
// cargo test -p lynx-ide an_installed_package_runs -- --ignored --nocapture`.
#[test]
#[ignore = "needs a served engine package"]
fn an_installed_package_runs() {
    use crate::browser::browser_service::{BrowserEvents, BrowserService, Frame, FrameSink};
    use crate::browser::browser_state::BrowserState;

    struct Nowhere;
    impl BrowserEvents for Nowhere {
        fn state_changed(&self, _state: &BrowserState) {}
    }
    impl FrameSink for Nowhere {
        fn frame(&self, _page: lynx_browser_protocol::message::PageId, _frame: Frame) {}
    }

    let url = std::env::var(lynx_browser_protocol::engine::engine_manifest::MANIFEST_URL_ENV)
        .expect("the manifest url is in the environment");
    let home = tempfile::tempdir().unwrap();
    let mut reported = Vec::new();
    install(home.path(), &url, false, &mut |progress| {
        if reported.last() != Some(&progress.phase) {
            reported.push(progress.phase);
        }
    })
    .expect("installs");
    println!("phases: {reported:?}");
    assert_eq!(read_status(home.path()).state, EngineState::Ready);

    let service = Arc::new(BrowserService::new(
        home.path().to_path_buf(),
        Arc::new(Nowhere),
        Arc::new(Nowhere),
    ));
    service.set_default_size(640, 480, 1.0);
    let page = service
        .page_for(&super::page_owner::PageOwner::Workspace {
            worktree_path: "test".into(),
        })
        .expect("the installed engine makes a page");
    let answer = service
        .cdp(
            page,
            "Runtime.evaluate",
            serde_json::json!({ "expression": "6 * 7", "returnByValue": true }),
            Duration::from_secs(10),
        )
        .expect("the page answers");
    assert_eq!(answer["result"]["value"], 42);
    service.shutdown();
}
