//! Run with LYNX_TEST_BROWSER_HOST pointing to a built browser engine.
use lynx_browser_protocol::link::{HostLink, LinkEvent};
use lynx_browser_protocol::message::{FromHost, PageCommand, PageEvent, ToHost};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

// Use the same HTTP origin before and after the host exits. Each new page reports
// the previous value before setting a synthetic cookie and a localStorage entry.
const HTML: &str = r#"<!doctype html><script>
const old = localStorage.getItem('probe') || 'empty';
const cookie = document.cookie.includes('probe=stored') ? 'stored' : 'empty';
document.cookie = 'probe=stored; Max-Age=3600; Path=/';
localStorage.setItem('probe','stored');
document.title = 'result-' + old + '-' + cookie;
</script>"#;

fn session(host: &Path, cache: &Path, url: &str, restart: bool) {
    let (tx, rx) = mpsc::channel();
    let link = HostLink::spawn_with_cache(host, cache, move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    let wait = |predicate: &dyn Fn(&FromHost) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            let message = rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            match message {
                LinkEvent::Closed => panic!("host closed before the expected event"),
                LinkEvent::Message(FromHost::Page {
                    event: PageEvent::Frame { slot, .. },
                    ..
                }) => link.send(&ToHost::FrameDone { slot }).unwrap(),
                LinkEvent::Message(msg) if predicate(&msg) => return msg,
                _ => {}
            }
        }
    };
    wait(&|m| matches!(m, FromHost::Ready));
    for (page, key, temporary, expect_saved) in [
        (1, "a", false, restart),
        (2, "b", true, false),
        (3, "a", false, true),
        (4, "b", true, true),
    ] {
        link.send(&ToHost::CreatePage {
            page,
            profile_key: key.repeat(64),
            temporary,
        })
        .unwrap();
        wait(&|m| matches!(m,FromHost::PageCreated{page:id} if *id==page));
        link.send(&ToHost::Page {
            page,
            command: PageCommand::Navigate { url: url.into() },
        })
        .unwrap();
        let result = wait(
            &|m| matches!(m,FromHost::Page{page:id,event:PageEvent::Title{title}} if *id==page && title.starts_with("result-")),
        );
        let FromHost::Page {
            event: PageEvent::Title { title },
            ..
        } = result
        else {
            unreachable!()
        };
        assert_eq!(
            title,
            if expect_saved {
                "result-stored-stored"
            } else {
                "result-empty-empty"
            },
            "restart={restart}, page={page}"
        );
    }
    link.shutdown();
}

#[test]
#[ignore = "requires the standalone CEF host"]
fn storage_and_cookies_follow_the_profile_across_a_real_restart() {
    let host = std::env::var_os("LYNX_TEST_BROWSER_HOST").expect("set LYNX_TEST_BROWSER_HOST");
    let cache = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut request = [0; 1024];
            if let Ok(1..) = stream.read(&mut request) {
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{HTML}",
                    HTML.len()
                );
            }
        }
    });
    for restart in [false, true] {
        session(Path::new(&host), cache.path(), &url, restart);
    }
}

#[cfg(unix)]
#[test]
fn a_linked_parent_cannot_redirect_profile_files_or_change_permissions() {
    use lynx_browser_protocol::link::LinkError;
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = tempfile::tempdir().unwrap();
    let real = temp.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let alias = temp.path().join("alias");
    symlink(&real, &alias).unwrap();
    let original = std::fs::metadata(&real).unwrap().permissions().mode();
    for root in [alias.clone(), alias.join("cache")] {
        let result = HostLink::spawn_with_cache(&temp.path().join("missing-host"), &root, |_| {});
        assert!(matches!(result, Err(LinkError::Cache(_))));
    }
    assert!(!real.join("cache").exists());
    assert_eq!(
        std::fs::metadata(real).unwrap().permissions().mode(),
        original
    );
}

#[cfg(unix)]
#[test]
fn failed_host_start_preserves_the_private_profile_directory() {
    use lynx_browser_protocol::link::LinkError;
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("profiles");
    let start = || HostLink::spawn_with_cache(&temp.path().join("missing-host"), &root, |_| {});
    assert!(matches!(start(), Err(LinkError::Start(_))));
    assert_eq!(
        std::fs::metadata(&root).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let marker = root.join("marker");
    std::fs::write(&marker, "kept").unwrap();
    assert!(matches!(start(), Err(LinkError::Start(_))));
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "kept");
}
