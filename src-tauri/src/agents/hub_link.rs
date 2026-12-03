//! The wire between the hub and the processes that report to it. On Unix the hub listens on a socket
//! file in the app's home folder, which is the same path after every restart. On Windows it still
//! listens on a loopback port; shortcut: named pipe on Windows not verified, migrate later.

use std::io::{self, Read, Write};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;

#[cfg(unix)]
use std::fs;
#[cfg(windows)]
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};

/// The socket file's name in the app's home folder.
#[cfg(unix)]
pub const SOCKET_FILE: &str = "hub.sock";

/// Where the hub listens, as sessions and their clients name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    #[cfg(unix)]
    Socket(PathBuf),
    #[cfg(windows)]
    Port(u16),
}

pub enum Listener {
    #[cfg(unix)]
    Socket(UnixListener),
    #[cfg(windows)]
    Port(TcpListener),
}

/// One connection, either side of it: the hub's accepted one or a client's.
pub enum Stream {
    #[cfg(unix)]
    Socket(UnixStream),
    #[cfg(windows)]
    Port(TcpStream),
}

impl Listener {
    /// Starts listening for `home`, and returns the endpoint sessions must use to reach it.
    pub fn open(home: &Path) -> io::Result<(Self, Endpoint)> {
        #[cfg(unix)]
        {
            fs::create_dir_all(home)?;
            let path = home.join(SOCKET_FILE);
            // A socket left by an earlier run would make bind fail. The app runs once per home, so
            // nothing live is replaced.
            let _ = fs::remove_file(&path);
            // The system caps a socket path (108 bytes on Linux, 104 on macOS), so a long data folder is refused.
            let listener = UnixListener::bind(&path).map_err(|error| match error.kind() {
                io::ErrorKind::InvalidInput => io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("the socket path {} is longer than the system allows; use a shorter data folder", path.display()),
                ),
                _ => error,
            })?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
            Ok((Self::Socket(listener), Endpoint::Socket(path)))
        }
        #[cfg(windows)]
        {
            let _ = home;
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
            let port = listener.local_addr()?.port();
            Ok((Self::Port(listener), Endpoint::Port(port)))
        }
    }

    pub fn accept(&self) -> io::Result<Stream> {
        match self {
            #[cfg(unix)]
            Self::Socket(listener) => listener.accept().map(|(stream, _)| Stream::Socket(stream)),
            #[cfg(windows)]
            Self::Port(listener) => listener.accept().map(|(stream, _)| Stream::Port(stream)),
        }
    }
}

impl Stream {
    /// Connects to the hub at `endpoint`. `timeout` bounds a TCP connect; a socket file connects at
    /// once. shortcut: a socket connect has no timeout here, a full backlog would wait, upgrade if seen.
    pub fn connect(endpoint: &Endpoint, timeout: Duration) -> io::Result<Self> {
        match endpoint {
            #[cfg(unix)]
            Endpoint::Socket(path) => {
                let _ = timeout;
                UnixStream::connect(path).map(Self::Socket)
            }
            #[cfg(windows)]
            Endpoint::Port(port) => {
                TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, *port)), timeout)
                    .map(Self::Port)
            }
        }
    }

    pub fn set_read_timeout(&self, timeout: Duration) {
        let _ = match self {
            #[cfg(unix)]
            Self::Socket(stream) => stream.set_read_timeout(Some(timeout)),
            #[cfg(windows)]
            Self::Port(stream) => stream.set_read_timeout(Some(timeout)),
        };
    }

    pub fn set_write_timeout(&self, timeout: Duration) {
        let _ = match self {
            #[cfg(unix)]
            Self::Socket(stream) => stream.set_write_timeout(Some(timeout)),
            #[cfg(windows)]
            Self::Port(stream) => stream.set_write_timeout(Some(timeout)),
        };
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::Socket(stream) => stream.read(buf),
            #[cfg(windows)]
            Self::Port(stream) => stream.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::Socket(stream) => stream.write(buf),
            #[cfg(windows)]
            Self::Port(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Socket(stream) => stream.flush(),
            #[cfg(windows)]
            Self::Port(stream) => stream.flush(),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_client_reaches_the_listener_through_the_socket_file() {
        let home = tempfile::tempdir().expect("temp dir");
        let (listener, endpoint) = Listener::open(home.path()).expect("open");
        let server = std::thread::spawn(move || {
            let mut stream = listener.accept().expect("accept");
            let mut text = String::new();
            stream.read_to_string(&mut text).expect("read");
            text
        });

        let mut client = Stream::connect(&endpoint, Duration::from_secs(1)).expect("connect");
        client.write_all(b"ping").expect("write");
        drop(client);

        assert_eq!(server.join().expect("server"), "ping");
        assert_eq!(endpoint, Endpoint::Socket(home.path().join(SOCKET_FILE)));
    }

    #[test]
    fn the_socket_file_is_only_for_its_owner() {
        let home = tempfile::tempdir().expect("temp dir");
        let (_listener, endpoint) = Listener::open(home.path()).expect("open");

        let Endpoint::Socket(path) = endpoint;
        let mode = fs::metadata(path).expect("metadata").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_socket_left_by_an_earlier_run_is_replaced() {
        let home = tempfile::tempdir().expect("temp dir");
        let (first, _) = Listener::open(home.path()).expect("first run");
        drop(first);

        let reopened = Listener::open(home.path());

        assert!(reopened.is_ok());
    }

    #[test]
    fn a_data_folder_too_long_for_the_socket_path_is_refused_with_its_reason() {
        let home = tempfile::tempdir().expect("temp dir");
        let long = home.path().join("x".repeat(120));

        let error = Listener::open(&long).err().expect("refused");

        assert!(error.to_string().contains("longer than the system allows"));
    }

    #[test]
    fn nothing_listening_is_an_error_not_a_hang() {
        let endpoint = Endpoint::Socket(PathBuf::from("/nonexistent-lynx-hub/hub.sock"));

        assert!(Stream::connect(&endpoint, Duration::from_secs(1)).is_err());
    }
}
