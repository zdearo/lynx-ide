//! Live PTY sessions with bounded, off-UI-thread parsing and an on-demand viewport snapshot.
use anyhow::{Context as _, Result, anyhow, ensure};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{SyncSender, TrySendError, sync_channel},
    },
    thread,
};

const INITIAL_ROWS: u16 = 24;
const INITIAL_COLS: u16 = 100;
const MAX_ROWS: u16 = 160;
const MAX_COLS: u16 = 320;
const SCROLLBACK_ROWS: usize = 1_000;
const READ_BATCH: usize = 8_192;
const INPUT_ITEMS: usize = 16;
const MAX_INPUT_BYTES: usize = 16_384;

#[derive(Debug, Clone)]
pub struct TerminalFrame {
    pub revision: u64,
    pub rows: Vec<String>,
    pub output_bytes: u64,
    pub exited: bool,
}

struct Shared {
    parser: Mutex<vt100::Parser>,
    revision: AtomicU64,
    bytes: AtomicU64,
    exited: AtomicBool,
    changed: async_channel::Sender<()>,
}

/// A standalone shell or explicitly requested agent process. Dropping it closes the PTY.
/// Nothing is spawned until the user actually opens a terminal.
pub struct TerminalSession {
    state: Arc<Shared>,
    input_queue: SyncSender<Vec<u8>>,
    updates: async_channel::Receiver<()>,
    controller: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

impl TerminalSession {
    pub fn spawn(cwd: &Path, program: &str, args: &[String]) -> Result<Self> {
        let pair = native_pty_system()
            .openpty(dimensions(INITIAL_ROWS, INITIAL_COLS))
            .context("open local PTY")?;
        let mut input = pair.master.take_writer().context("open PTY writer")?;
        let mut output = pair.master.try_clone_reader().context("open PTY reader")?;
        let mut command = CommandBuilder::new(program);
        command.cwd(cwd);
        command.args(args);
        command.env("TERM", "xterm-256color");
        let mut child = pair
            .slave
            .spawn_command(command)
            .context("launch terminal process")?;
        let killer = child.clone_killer();
        drop(pair.slave);

        let (changed, updates) = async_channel::bounded(1);
        let state = Arc::new(Shared {
            parser: Mutex::new(vt100::Parser::new(
                INITIAL_ROWS,
                INITIAL_COLS,
                SCROLLBACK_ROWS,
            )),
            revision: AtomicU64::new(1),
            bytes: AtomicU64::new(0),
            exited: AtomicBool::new(false),
            changed,
        });
        let reader = Arc::clone(&state);
        thread::spawn(move || {
            let mut buffer = [0; READ_BATCH];
            loop {
                let len = match output.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(len) => len,
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                if let Ok(mut parser) = reader.parser.lock() {
                    parser.process(&buffer[..len]);
                    reader.bytes.fetch_add(len as u64, Ordering::Relaxed);
                    reader.revision.fetch_add(1, Ordering::Release);
                    drop(parser);
                    let _ = reader.changed.try_send(());
                } else {
                    break;
                }
            }
            reader.exited.store(true, Ordering::Release);
            reader.revision.fetch_add(1, Ordering::Release);
            let _ = reader.changed.try_send(());
            reader.changed.close();
        });
        let (input_queue, writes) = sync_channel::<Vec<u8>>(INPUT_ITEMS);
        thread::spawn(move || {
            for bytes in writes {
                if input.write_all(&bytes).is_err() || input.flush().is_err() {
                    break;
                }
            }
        });
        thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(Self {
            state,
            input_queue,
            updates,
            controller: pair.master,
            killer,
        })
    }

    /// A single-slot notification channel; it never queues frames or blocks the PTY.
    pub fn updates(&self) -> async_channel::Receiver<()> {
        self.updates.clone()
    }

    pub fn revision(&self) -> u64 {
        self.state.revision.load(Ordering::Acquire)
    }

    /// No GTK/WebView nor foreground process is needed. Returns None rather than waiting on parsing.
    pub fn snapshot(&self) -> Option<TerminalFrame> {
        self.snapshot_at(0)
    }

    pub fn snapshot_at(&self, history_lines: usize) -> Option<TerminalFrame> {
        let mut parser = self.state.parser.try_lock().ok()?;
        parser
            .screen_mut()
            .set_scrollback(history_lines.min(SCROLLBACK_ROWS));
        let screen = parser.screen();
        let (_, cols) = screen.size();
        let rows = screen.rows(0, cols).collect();
        parser.screen_mut().set_scrollback(0);
        Some(TerminalFrame {
            revision: self.revision(),
            rows,
            output_bytes: self.state.bytes.load(Ordering::Relaxed),
            exited: self.state.exited.load(Ordering::Acquire),
        })
    }

    pub fn input(&self, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() <= MAX_INPUT_BYTES,
            "Input exceeds the 16 KiB terminal message limit"
        );
        self.input_queue
            .try_send(bytes.to_vec())
            .map_err(|err| match err {
                TrySendError::Full(_) => anyhow!("Terminal input is busy; try again"),
                TrySendError::Disconnected(_) => anyhow!("Terminal input is closed"),
            })
    }

    pub fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        ensure!(
            (1..=MAX_ROWS).contains(&rows) && (1..=MAX_COLS).contains(&cols),
            "Invalid terminal dimensions"
        );
        self.controller
            .resize(dimensions(rows, cols))
            .context("resize PTY")?;
        self.state
            .parser
            .lock()
            .map_err(|_| anyhow!("Terminal parser stopped"))?
            .screen_mut()
            .set_size(rows, cols);
        self.state.revision.fetch_add(1, Ordering::Release);
        let _ = self.state.changed.try_send(());
        Ok(())
    }

    pub fn exited(&self) -> bool {
        self.state.exited.load(Ordering::Acquire)
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        if !self.exited() {
            // The waiter owns the child and reaps it. The UI never waits on the child.
            let _ = self.killer.kill();
        }
    }
}

fn dimensions(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

#[cfg(all(unix, test))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_for(session: &TerminalSession, wanted: &str) -> TerminalFrame {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(4) {
            if let Some(frame) = session.snapshot()
                && frame.rows.iter().any(|row| row.contains(wanted))
            {
                return frame;
            }
            thread::sleep(Duration::from_millis(8));
        }
        panic!("PTY never printed {wanted}");
    }

    #[test]
    fn a_real_shell_reads_input_and_preserves_the_worktree_directory() -> Result<()> {
        let root = tempfile::tempdir()?;
        let session = TerminalSession::spawn(
            root.path(),
            "/bin/sh",
            &["-c".into(), "stty -echo; printf READY\\n; IFS= read -r answer; printf 'reply:%s\\n' \"$answer\"; pwd -P".into()],
        )?;
        let base = wait_for(&session, "READY");
        session.input(b"hello\n")?;
        let frame = wait_for(&session, "reply:hello");
        assert!(frame.revision > base.revision);
        let cwd = root.path().canonicalize()?;
        wait_for(&session, &cwd.to_string_lossy());
        Ok(())
    }

    #[test]
    fn resize_changes_the_screen_and_rejects_unbounded_allocations() -> Result<()> {
        let session =
            TerminalSession::spawn(Path::new("/"), "/bin/sh", &["-c".into(), "sleep 4".into()])?;
        session.resize(8, 30)?;
        assert_eq!(session.snapshot().context("snapshot")?.rows.len(), 8);
        assert!(session.resize(0, 30).is_err());
        assert!(session.resize(200, 30).is_err());
        assert!(session.input(&vec![b'a'; MAX_INPUT_BYTES + 1]).is_err());
        Ok(())
    }
}
