use super::*;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::AtomicBool;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A host stand-in: streams go to a real loopback HTTP server, and `online` is its connection.
struct LoopbackOpener {
    host_port: u16,
    online: Arc<AtomicBool>,
}

impl LoopbackOpener {
    fn serving(body: &'static str) -> (Arc<dyn TunnelOpener>, Arc<AtomicBool>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let host_port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut socket) = stream else { continue };
                let mut request = [0u8; 4096];
                let _ = socket.read(&mut request);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes());
            }
        });
        let online = Arc::new(AtomicBool::new(true));
        (
            Arc::new(Self {
                host_port,
                online: Arc::clone(&online),
            }),
            online,
        )
    }
}

impl TunnelOpener for LoopbackOpener {
    fn ensure_connected(&self) -> Result<(), String> {
        if self.online.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err("host offline".to_owned())
        }
    }

    fn connected(&self) -> bool {
        self.online.load(Ordering::Acquire)
    }

    fn open(&self, _port: u16) -> Result<TunnelStream, String> {
        if !self.connected() {
            return Err("host offline".to_owned());
        }
        let mut upstream =
            TcpStream::connect((Ipv4Addr::LOCALHOST, self.host_port)).map_err(|e| e.to_string())?;
        let mut down_stream = upstream.try_clone().unwrap();
        let (to_host, upload) = mpsc::sync_channel::<Vec<u8>>(64);
        let (download, from_host) = mpsc::sync_channel::<TunnelEvent>(64);
        thread::spawn(move || {
            while let Ok(data) = upload.recv() {
                if upstream.write_all(&data).is_err() {
                    break;
                }
            }
            let _ = upstream.shutdown(Shutdown::Write);
        });
        thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            loop {
                match down_stream.read(&mut buffer) {
                    Ok(0) => {
                        let _ = download.send(TunnelEvent::Closed);
                        break;
                    }
                    Ok(count) => {
                        if download
                            .send(TunnelEvent::Data(buffer[..count].to_vec()))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(_) => {
                        let _ = download.send(TunnelEvent::Error);
                        break;
                    }
                }
            }
        });
        Ok(TunnelStream { to_host, from_host })
    }
}

#[test]
fn rejects_an_invalid_port_before_registering_a_preview() {
    let previews = RemotePreviews::default();
    let (opener, _) = LoopbackOpener::serving("alpha");
    assert!(
        previews
            .start(host("alpha", "test-alpha"), opener, 0)
            .is_err()
    );
    assert!(previews.list().is_empty());
}

#[test]
fn two_previews_are_isolated_across_disconnect_and_recovery() {
    let previews = RemotePreviews::default();
    let (opener_a, online_a) = LoopbackOpener::serving("alpha");
    let (opener_b, _) = LoopbackOpener::serving("beta");
    let a = host("alpha", "test-alpha");
    let b = host("beta", "test-beta");
    let alpha = previews
        .start(a.clone(), Arc::clone(&opener_a), 5173)
        .unwrap();
    let beta = previews.start(b.clone(), opener_b, 5173).unwrap();
    assert_ne!(alpha.local_port, beta.local_port);
    assert_eq!(
        previews
            .start(a.clone(), Arc::clone(&opener_a), 5173)
            .unwrap()
            .id,
        alpha.id
    );
    until(|| previews.get(&alpha.id).unwrap().state == RemotePreviewState::Ready);
    until(|| previews.get(&beta.id).unwrap().state == RemotePreviewState::Ready);
    assert_eq!(body(&alpha), "alpha");
    assert_eq!(body(&beta), "beta");
    for _ in 0..8 {
        assert_eq!(body(&alpha), "alpha");
        assert_eq!(body(&beta), "beta");
    }

    online_a.store(false, Ordering::Release);
    until(|| previews.get(&alpha.id).unwrap().state == RemotePreviewState::Disconnected);
    assert_eq!(
        previews.get(&beta.id).unwrap().state,
        RemotePreviewState::Ready
    );
    assert_eq!(body(&beta), "beta");
    // The original listener reserves the address, but rejects requests while
    // the host is offline instead of retaining them for a future upstream.
    assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, alpha.local_port)).is_err());
    let mut offline_request = TcpStream::connect((Ipv4Addr::LOCALHOST, alpha.local_port)).unwrap();
    offline_request
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    match offline_request.read(&mut [0; 1]) {
        Ok(0) => {}
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
        result => panic!("offline socket was not promptly closed: {result:?}"),
    }
    online_a.store(true, Ordering::Release);
    let resumed = previews
        .start(a.clone(), Arc::clone(&opener_a), 5173)
        .unwrap();
    assert_eq!(resumed.id, alpha.id);
    assert_eq!(resumed.local_port, alpha.local_port);
    assert_eq!(resumed.url, alpha.url);
    until(|| previews.get(&alpha.id).unwrap().state == RemotePreviewState::Ready);
    assert_eq!(body(&alpha), "alpha");
    assert_eq!(body(&beta), "beta");

    previews.stop(&alpha.id);
    assert!(previews.get(&alpha.id).is_err());
    until(|| TcpStream::connect((Ipv4Addr::LOCALHOST, alpha.local_port)).is_err());
    assert_eq!(body(&beta), "beta");
    previews.shutdown();
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, beta.local_port)).is_err());
}

fn host(id: &str, alias: &str) -> RemoteHost {
    RemoteHost {
        id: id.to_owned(),
        label: id.to_owned(),
        alias: alias.to_owned(),
        server_directory: None,
        status: Default::default(),
        connection_detail: None,
    }
}

fn until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "preview state did not settle");
        thread::sleep(Duration::from_millis(40));
    }
}

fn body(preview: &RemotePreview) -> String {
    let mut socket = TcpStream::connect((Ipv4Addr::LOCALHOST, preview.local_port)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        socket,
        "GET / HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        preview.local_port
    )
    .unwrap();
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    reader.read_line(&mut line).expect("HTTP response status");
    assert!(
        line.starts_with("HTTP/1.1 200"),
        "unexpected status: {line:?}"
    );
    let mut length = None;
    loop {
        line.clear();
        assert!(
            reader.read_line(&mut line).unwrap() > 0,
            "incomplete headers"
        );
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
    }
    let mut body = vec![0; length.expect("HTTP response Content-Length")];
    reader
        .read_exact(&mut body)
        .expect("complete HTTP response body");
    String::from_utf8(body).unwrap()
}

/// The opener a real fixture host needs: its multiplexed server connection.
#[cfg(all(test, unix))]
fn fixture_opener(host: &RemoteHost) -> Arc<dyn TunnelOpener> {
    Arc::new(EndpointOpener(
        crate::remote::server_fixture::endpoint(host).unwrap(),
    ))
}

#[test]
#[ignore = "requires the authenticated, disposable e2e/remote SSH fixture"]
fn two_authenticated_previews_are_isolated_across_disconnect_and_recovery() {
    let fixture = PathBuf::from(std::env::var_os("LYNX_REMOTE_FIXTURE").expect("fixture path"));
    let directory = fixture.parent().expect("fixture directory");
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&fixture).unwrap()).unwrap();
    let a = host("alpha", meta["hosts"]["alpha"]["alias"].as_str().unwrap());
    let b = host("beta", meta["hosts"]["beta"]["alias"].as_str().unwrap());
    let port = u16::try_from(meta["remotePort"].as_u64().unwrap()).unwrap();
    let previews = RemotePreviews::default();
    let alpha = previews.start(a.clone(), fixture_opener(&a), port).unwrap();
    let beta = previews.start(b.clone(), fixture_opener(&b), port).unwrap();
    assert_ne!(alpha.local_port, beta.local_port);
    assert_eq!(
        previews
            .start(a.clone(), fixture_opener(&a), port)
            .unwrap()
            .id,
        alpha.id
    );
    until(|| previews.get(&alpha.id).unwrap().state == RemotePreviewState::Ready);
    until(|| previews.get(&beta.id).unwrap().state == RemotePreviewState::Ready);
    assert_eq!(body(&alpha), "alpha");
    assert_eq!(body(&beta), "beta");
    for _ in 0..8 {
        assert_eq!(body(&alpha), "alpha");
        assert_eq!(body(&beta), "beta");
    }

    let offline = directory.join("alpha.offline");
    std::fs::write(&offline, b"").unwrap();
    until(|| previews.get(&alpha.id).unwrap().state == RemotePreviewState::Disconnected);
    assert_eq!(
        previews.get(&beta.id).unwrap().state,
        RemotePreviewState::Ready
    );
    assert_eq!(body(&beta), "beta");
    assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, alpha.local_port)).is_err());
    let mut offline_request = TcpStream::connect((Ipv4Addr::LOCALHOST, alpha.local_port)).unwrap();
    offline_request
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    match offline_request.read(&mut [0; 1]) {
        Ok(0) => {}
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
        result => panic!("offline socket was not promptly closed: {result:?}"),
    }
    std::fs::remove_file(offline).unwrap();
    until(|| {
        std::fs::read_to_string(directory.join("alpha.state"))
            .unwrap_or_default()
            .trim()
            == "online"
    });
    let resumed = previews.start(a.clone(), fixture_opener(&a), port).unwrap();
    assert_eq!(resumed.id, alpha.id);
    assert_eq!(resumed.local_port, alpha.local_port);
    assert_eq!(resumed.url, alpha.url);
    until(|| previews.get(&alpha.id).unwrap().state == RemotePreviewState::Ready);
    assert_eq!(body(&alpha), "alpha");
    assert_eq!(body(&beta), "beta");

    previews.stop(&alpha.id);
    assert!(previews.get(&alpha.id).is_err());
    until(|| TcpStream::connect((Ipv4Addr::LOCALHOST, alpha.local_port)).is_err());
    assert_eq!(body(&beta), "beta");
    previews.shutdown();
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, beta.local_port)).is_err());
}

#[test]
#[ignore = "requires the SSH fixture with --allow-dev-servers, Node, and Chromium"]
fn actual_vite_hmr_goes_to_the_edited_host_without_reloading_the_other() {
    use crate::remote::server_fixture;
    use lynx_core::files::file_content::FileText;
    use lynx_server::rpc::Operation;

    let fixture = PathBuf::from(std::env::var_os("LYNX_REMOTE_FIXTURE").expect("fixture path"));
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&fixture).unwrap()).unwrap();
    let alpha_meta = &meta["hosts"]["alpha"];
    let a = host("alpha", alpha_meta["alias"].as_str().unwrap());
    let b = host("beta", meta["hosts"]["beta"]["alias"].as_str().unwrap());
    let port = u16::try_from(meta["remotePort"].as_u64().unwrap()).unwrap();
    let previews = RemotePreviews::default();
    let alpha = previews.start(a.clone(), fixture_opener(&a), port).unwrap();
    let beta = previews.start(b.clone(), fixture_opener(&b), port).unwrap();
    until(|| previews.get(&alpha.id).unwrap().state == RemotePreviewState::Ready);
    until(|| previews.get(&beta.id).unwrap().state == RemotePreviewState::Ready);

    let script = std::env::var_os("LYNX_HMR_SCRIPT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../e2e/remote/vite-hmr.mjs"),
        PathBuf::from,
    );
    let mut node = ChildGuard(
        std::process::Command::new("node")
            .arg(script)
            .arg(&fixture)
            .args([&alpha.url, &beta.url])
            .stdout(Stdio::piped())
            .spawn()
            .expect("start Vite/Chromium test"),
    );
    let stdout = node.0.stdout.take().unwrap();
    let (send, receive) = mpsc::channel();
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let ready = receive
        .recv_timeout(Duration::from_secs(30))
        .expect("both HMR sockets ready");
    assert_eq!(ready, "READY_FOR_SSH_EDIT");
    let checkout = server_fixture::inspect(&a, alpha_meta["root"].as_str().unwrap()).unwrap();
    let document: FileText = server_fixture::call(
        &a,
        &checkout,
        Operation::Read {
            path: "main.js".into(),
        },
    )
    .unwrap();
    let updated = document.content.replace("alpha-before", "alpha-after");
    assert_ne!(document.content, updated);
    let _: FileText = server_fixture::call(
        &a,
        &checkout,
        Operation::Write {
            path: "main.js".into(),
            content: updated,
            expected_hash: Some(document.hash),
        },
    )
    .unwrap();
    let outcome = receive
        .recv_timeout(Duration::from_secs(20))
        .expect("observed HMR update");
    assert!(outcome.starts_with("PASS:"), "{outcome}");
    println!("{outcome}");
    assert_eq!(
        receive.recv_timeout(Duration::from_secs(10)).unwrap(),
        "READY_FOR_SSH_DROP"
    );
    let directory = fixture.parent().unwrap();
    let offline = directory.join("alpha.offline");
    std::fs::write(&offline, b"").unwrap();
    until(|| previews.get(&alpha.id).unwrap().state == RemotePreviewState::Disconnected);
    assert_eq!(
        previews.get(&beta.id).unwrap().state,
        RemotePreviewState::Ready
    );
    std::fs::remove_file(offline).unwrap();
    until(|| {
        std::fs::read_to_string(directory.join("alpha.state"))
            .unwrap_or_default()
            .trim()
            == "online"
    });
    let resumed = previews.start(a.clone(), fixture_opener(&a), port).unwrap();
    assert_eq!((&resumed.id, &resumed.url), (&alpha.id, &alpha.url));
    until(|| previews.get(&alpha.id).unwrap().state == RemotePreviewState::Ready);
    assert_eq!(
        receive.recv_timeout(Duration::from_secs(22)).unwrap(),
        "READY_FOR_SECOND_SSH_EDIT"
    );
    let document: FileText = server_fixture::call(
        &a,
        &checkout,
        Operation::Read {
            path: "main.js".into(),
        },
    )
    .unwrap();
    let updated = document.content.replace("alpha-after", "alpha-recovered");
    let _: FileText = server_fixture::call(
        &a,
        &checkout,
        Operation::Write {
            path: "main.js".into(),
            content: updated,
            expected_hash: Some(document.hash),
        },
    )
    .unwrap();
    let outcome = receive
        .recv_timeout(Duration::from_secs(20))
        .expect("observed HMR after reconnect");
    assert!(outcome.starts_with("RECOVERED:"), "{outcome}");
    println!("{outcome}");
    until(|| {
        node.0
            .try_wait()
            .unwrap()
            .is_some_and(|status| status.success())
    });
    reader.join().unwrap();
    previews.shutdown();
}
