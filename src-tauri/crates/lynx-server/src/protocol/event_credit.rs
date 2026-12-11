use std::sync::{Condvar, Mutex};
use std::time::Duration;

use crate::protocol::STREAM_WINDOW;

/// Each producer waits outside the multiplexer's locks.
pub struct EventCredit {
    available: Mutex<Option<usize>>,
    changed: Condvar,
}

impl Default for EventCredit {
    fn default() -> Self {
        Self {
            available: Mutex::new(Some(STREAM_WINDOW)),
            changed: Condvar::new(),
        }
    }
}

impl EventCredit {
    pub fn take(&self, timeout: Duration) -> bool {
        let Ok(available) = self.available.lock() else {
            return false;
        };
        let Ok((mut available, _)) = self
            .changed
            .wait_timeout_while(available, timeout, |slots| *slots == Some(0))
        else {
            return false;
        };
        match available.as_mut() {
            Some(slots) if *slots > 0 => {
                *slots -= 1;
                true
            }
            _ => false,
        }
    }

    pub fn release(&self) {
        if let Ok(mut available) = self.available.lock()
            && let Some(slots) = available.as_mut()
            && *slots < STREAM_WINDOW
        {
            *slots += 1;
            self.changed.notify_one();
        }
    }

    pub fn close(&self) {
        if let Ok(mut available) = self.available.lock() {
            *available = None;
            self.changed.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;

    #[test]
    fn exhausted_stream_waits_for_credit_without_stalling_another_stream() {
        let slow = EventCredit::default();
        let fast = EventCredit::default();
        for _ in 0..STREAM_WINDOW {
            assert!(slow.take(Duration::ZERO));
        }
        assert!(!slow.take(Duration::ZERO));
        assert!(fast.take(Duration::ZERO));

        let (completed, waiting) = mpsc::channel();
        thread::scope(|scope| {
            scope.spawn(|| {
                assert!(slow.take(Duration::from_secs(2)));
                completed.send(b"next event").unwrap();
            });
            assert!(matches!(waiting.try_recv(), Err(mpsc::TryRecvError::Empty)));
            slow.release();
            assert_eq!(
                waiting.recv_timeout(Duration::from_secs(2)).unwrap(),
                b"next event"
            );
        });
        slow.close();
        slow.release();
        assert!(!slow.take(Duration::ZERO));
    }
}
