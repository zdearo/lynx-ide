//! The connection between Lynx and the host: a local socket, which is a Unix domain socket on
//! Linux and macOS and a named pipe on Windows (`interprocess` papers over the difference). One
//! side listens and the host connects to the address it is given on its command line.

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use interprocess::ConnectWaitMode;

#[cfg(target_os = "linux")]
use interprocess::local_socket::traits::StreamCommon as _;
use interprocess::local_socket::traits::{Listener as _, Stream as _};
use interprocess::local_socket::{
    ConnectOptions, ListenerNonblockingMode, ListenerOptions, Name, Stream,
};
#[cfg(unix)]
use interprocess::local_socket::{GenericFilePath, ToFsName};
#[cfg(windows)]
use interprocess::local_socket::{GenericNamespaced, ToNsName};

/// The address as a name the socket library takes: a file for a Unix socket, a pipe name on Windows.
fn name_of(address: &str) -> io::Result<Name<'_>> {
    #[cfg(unix)]
    {
        address.to_fs_name::<GenericFilePath>()
    }
    #[cfg(windows)]
    {
        address.to_ns_name::<GenericNamespaced>()
    }
}

/// An address nobody else can guess. A named pipe is not under a folder only its owner can enter,
/// so on Windows its name is what keeps another program from connecting.
#[cfg(windows)]
fn unguessable() -> String {
    use std::hash::{BuildHasher, Hasher};
    let random = || {
        std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish()
    };
    format!(
        "lynx-browser-{}-{:016x}{:016x}",
        std::process::id(),
        random(),
        random()
    )
}

pub struct Listener {
    inner: interprocess::local_socket::Listener,
    address: String,
}

impl Listener {
    /// Starts listening. On Unix the socket is a file in `dir`, which only its owner can enter.
    pub fn bind(dir: &Path) -> io::Result<Self> {
        #[cfg(unix)]
        let address = dir.join("link.sock").to_string_lossy().into_owned();
        #[cfg(windows)]
        let address = {
            let _ = dir;
            unguessable()
        };
        let inner = ListenerOptions::new()
            .name(name_of(&address)?)
            .create_sync()?;
        inner.set_nonblocking(ListenerNonblockingMode::Accept)?;
        Ok(Self { inner, address })
    }

    /// What the host is told to connect to.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The host that has connected, or None when none has yet.
    pub fn try_accept(&self) -> io::Result<Option<Connection>> {
        match self.inner.accept() {
            Ok(stream) => Ok(Some(Connection(Arc::new(stream)))),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// One end of the link. Clones share the connection, so one can read on its own thread while
/// another writes.
#[derive(Clone)]
pub struct Connection(Arc<Stream>);

impl Connection {
    pub fn connect(address: &str) -> io::Result<Self> {
        Ok(Self(Arc::new(Stream::connect(name_of(address)?)?)))
    }

    /// For one-shot callers that manage their own read/write deadline.
    pub fn connect_nonblocking(address: &str, timeout: Duration) -> io::Result<Self> {
        let stream = ConnectOptions::new()
            .name(name_of(address)?)
            .wait_mode(ConnectWaitMode::Timeout(timeout))
            .nonblocking_stream(true)
            .connect_sync()?;
        Ok(Self(Arc::new(stream)))
    }

    #[cfg(unix)]
    pub fn shutdown(&self) -> io::Result<()> {
        let Stream::UdSocket(stream) = &*self.0;
        stream.inner().shutdown(std::net::Shutdown::Both)
    }

    #[cfg(unix)]
    pub fn set_send_timeout(&self, timeout: Duration) -> io::Result<()> {
        self.0.set_send_timeout(Some(timeout))
    }

    /// Used for diagnostic attribution, not for authorizing a peer.
    #[cfg(target_os = "linux")]
    pub fn peer_pid(&self) -> Option<u32> {
        self.0.peer_creds().ok()?.pid()?.try_into().ok()
    }
}

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&*self.0).read(buffer)
    }
}

impl Write for Connection {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        (&*self.0).write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self.0).flush()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::{BufRead, BufReader};

    use super::*;

    #[test]
    fn a_host_connects_to_the_address_and_both_sides_can_talk_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let listener = Listener::bind(dir.path()).unwrap();
        assert!(listener.try_accept().unwrap().is_none(), "nobody yet");

        let address = listener.address().to_owned();
        let host = std::thread::spawn(move || {
            let mut connection = Connection::connect(&address).unwrap();
            writeln!(connection, "hello from the host").unwrap();
            let mut line = String::new();
            BufReader::new(connection.clone())
                .read_line(&mut line)
                .unwrap();
            line
        });

        let mut lynx = loop {
            if let Some(connection) = listener.try_accept().unwrap() {
                break connection;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let mut line = String::new();
        BufReader::new(lynx.clone()).read_line(&mut line).unwrap();
        assert_eq!(line, "hello from the host\n");
        writeln!(lynx, "hello from lynx").unwrap();
        assert_eq!(host.join().unwrap(), "hello from lynx\n");
    }

    #[test]
    fn connecting_to_nothing_fails() {
        let dir = tempfile::tempdir().unwrap();
        let address = dir
            .path()
            .join("missing.sock")
            .to_string_lossy()
            .into_owned();
        assert!(Connection::connect(&address).is_err());
    }
}
