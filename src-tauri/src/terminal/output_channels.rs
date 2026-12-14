//! Where each session's output goes: a channel per view, carrying raw bytes. An event would
//! put every chunk through JSON (escape characters double in size and the page parses them back);
//! a channel hands the page an `ArrayBuffer`.
//!
//! A session has one live attachment at a time. Attaching from the window that owns the
//! session gives a new generation, replaces the previous channel (even in the same window) and
//! revokes the old one. Controls and detaches are checked against the current window and
//! generation, so a stale view or a window that lost the terminal cannot write, resize or
//! detach the new owner's stream. Output that arrives while no view is attached stays in the
//! session's scrollback and is replayed by the next attach.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tauri::WebviewWindow;
use tauri::ipc::{Channel, InvokeResponseBody, IpcResponse};

use super::terminal_view_lease::{LeaseError, SessionLease};

/// A chunk of output as raw bytes. Sent through a channel it arrives as an `ArrayBuffer`; the
/// type exists because `InvokeResponseBody`, which carries that, has no description for the
/// generated TypeScript contract.
#[derive(specta::Type)]
pub struct OutputBytes(#[specta(type = Vec<u8>)] Vec<u8>);

impl IpcResponse for OutputBytes {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        Ok(InvokeResponseBody::Raw(self.0))
    }
}

/// One chunk on the wire: its `seq` as 4 little-endian bytes, then the text as UTF-8. The text is
/// a whole number of characters, so the page may hand it to the terminal as it is.
pub fn output_frame(seq: u32, text: &str) -> Vec<u8> {
    let mut frame = Vec::with_capacity(4 + text.len());
    frame.extend_from_slice(&seq.to_le_bytes());
    frame.extend_from_slice(text.as_bytes());
    frame
}

struct AttachedChannel {
    generation: u32,
    channel: Channel<OutputBytes>,
}

#[derive(Default)]
struct Inner {
    channels: HashMap<String, AttachedChannel>,
    leases: HashMap<String, SessionLease>,
    hooked: HashSet<String>,
}

#[derive(Default)]
pub struct OutputChannels {
    inner: Mutex<Inner>,
}

impl OutputChannels {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A view that attaches again (a reload) replaces the one before it. Kept for the local
    /// tests and single-window callers; the app attaches with the window identity below.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn attach(&self, id: &str, channel: Channel<OutputBytes>) {
        let mut inner = self.lock();
        let lease = inner.leases.entry(id.to_owned()).or_default();
        let generation = lease
            .attach(
                crate::windows::MAIN_WINDOW_LABEL,
                crate::windows::MAIN_WINDOW_LABEL,
            )
            .unwrap_or(1);
        inner.channels.insert(
            id.to_owned(),
            AttachedChannel {
                generation,
                channel,
            },
        );
    }

    /// Attaches `channel` for `window`, exclusively. The session's claimed owner must be
    /// `window`; the returned generation identifies this attachment for detaching and lets the
    /// screen discard an older attach response.
    pub fn attach_exclusive(
        &self,
        id: &str,
        window: &str,
        claimed_owner: &str,
        channel: Channel<OutputBytes>,
    ) -> Result<u32, LeaseError> {
        let mut inner = self.lock();
        let (result, remove_channel) = {
            let lease = inner.leases.entry(id.to_owned()).or_default();
            match lease.attach(window, claimed_owner) {
                Ok(generation) => (Ok(generation), false),
                Err(error) => {
                    // A claim that moved away from the window that held the channel leaves a
                    // stale attachment behind; revoke it so output stays in the session's replay.
                    (Err(error), lease.holder().is_none())
                }
            }
        };
        match result {
            Ok(generation) => {
                inner.channels.insert(
                    id.to_owned(),
                    AttachedChannel {
                        generation,
                        channel,
                    },
                );
                Ok(generation)
            }
            Err(error) => {
                if remove_channel {
                    inner.channels.remove(id);
                }
                Err(error)
            }
        }
    }

    /// Detaches the exact attachment identified by `window` and `generation`. A stale view
    /// cannot detach a newer attachment or another window's channel.
    pub fn detach_if(&self, id: &str, window: &str, generation: u32) -> bool {
        let mut inner = self.lock();
        let holder = {
            let Some(lease) = inner.leases.get_mut(id) else {
                return false;
            };
            lease.detach(window, generation).ok()
        };
        let Some(holder) = holder else {
            return false;
        };
        if inner
            .channels
            .get(id)
            .is_some_and(|attached| attached.generation == holder.generation)
        {
            inner.channels.remove(id);
        }
        true
    }

    /// Verifies that `window` may write to or resize the session. A window that is not the
    /// claimed owner is refused, and an attachment left in another window is revoked when the
    /// claim says `window` owns the session.
    pub fn authorize_control(
        &self,
        id: &str,
        window: &str,
        claimed_owner: &str,
    ) -> Result<(), LeaseError> {
        let mut inner = self.lock();
        let (outcome, revoked_generation) = {
            let lease = inner.leases.entry(id.to_owned()).or_default();
            let previous = lease.holder().cloned();
            let outcome = lease.authorize_control(window, claimed_owner);
            let current = lease.holder().cloned();
            // Any attachment revoked by the check (a claim that moved away from the attached
            // window, or a stale attachment in another window) loses its channel below, never
            // touching the new owner's stream.
            let revoked = previous.and_then(|old| {
                if current
                    .as_ref()
                    .is_none_or(|holder| holder.generation != old.generation)
                {
                    Some(old.generation)
                } else {
                    None
                }
            });
            (outcome, revoked)
        };
        if let Some(generation) = revoked_generation
            && inner
                .channels
                .get(id)
                .is_some_and(|attached| attached.generation == generation)
        {
            inner.channels.remove(id);
        }
        outcome
    }

    /// Forgets the session entirely, including its lease generation. Used when the session ends.
    pub fn detach_session(&self, id: &str) {
        let mut inner = self.lock();
        inner.channels.remove(id);
        inner.leases.remove(id);
    }

    /// Revokes the attachment before a session is started again under the same id.
    pub fn reset_session(&self, id: &str) {
        let mut inner = self.lock();
        inner.channels.remove(id);
        if let Some(lease) = inner.leases.get_mut(id) {
            lease.reset();
        }
    }

    /// Revokes every attachment held by a closing window. Sessions keep running and their
    /// output stays in the scrollback for the next owner; other windows are untouched.
    pub fn release_window(&self, window: &str) -> usize {
        let mut inner = self.lock();
        let mut released = 0;
        let ids: Vec<String> = inner
            .leases
            .iter()
            .filter(|(_, lease)| lease.attached_window() == Some(window))
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let holder = {
                let Some(lease) = inner.leases.get_mut(&id) else {
                    continue;
                };
                lease.release_window(window)
            };
            let Some(holder) = holder else {
                continue;
            };
            if inner
                .channels
                .get(&id)
                .is_some_and(|attached| attached.generation == holder.generation)
            {
                inner.channels.remove(&id);
            }
            released += 1;
        }
        inner.hooked.remove(window);
        released
    }

    /// Registers one `Destroyed` cleanup for a window label, called on first terminal attach.
    pub fn hook_window_destroy(self: &Arc<Self>, window: &WebviewWindow) {
        let label = window.label().to_owned();
        if !crate::windows::is_app_window(&label) {
            return;
        }
        {
            let mut inner = self.lock();
            if !inner.hooked.insert(label.clone()) {
                return;
            }
        }
        let channels = Arc::clone(self);
        window.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                channels.release_window(&label);
            }
        });
    }

    /// Output nobody is attached for is not lost: the session keeps it, and a snapshot has it.
    pub fn send(&self, id: &str, seq: u32, text: &str) {
        // Cloned, so the web view is not called with the lock held.
        let Some((generation, channel)) = ({
            let inner = self.lock();
            inner
                .channels
                .get(id)
                .map(|attached| (attached.generation, attached.channel.clone()))
        }) else {
            return;
        };
        if channel.send(OutputBytes(output_frame(seq, text))).is_err() {
            // The page is gone; a new view attaches its own channel.
            let mut inner = self.lock();
            let still_current = inner
                .channels
                .get(id)
                .is_some_and(|attached| attached.generation == generation);
            if still_current {
                inner.channels.remove(id);
                if let Some(lease) = inner.leases.get_mut(id) {
                    lease.revoke_generation(generation);
                }
            }
        }
    }

    // Only the tests read these; elsewhere they would be dead code.
    #[cfg(test)]
    pub fn is_attached(&self, id: &str) -> bool {
        self.lock().channels.contains_key(id)
    }

    #[cfg(test)]
    pub fn attached_window(&self, id: &str) -> Option<String> {
        self.lock()
            .leases
            .get(id)
            .and_then(|lease| lease.attached_window().map(str::to_owned))
    }

    #[cfg(test)]
    pub fn generation(&self, id: &str) -> u32 {
        self.lock()
            .leases
            .get(id)
            .map_or(0, |lease| lease.generation())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    type Frames = Arc<Mutex<Vec<Vec<u8>>>>;

    fn recording_channel() -> (Channel<OutputBytes>, Frames) {
        let received = Arc::new(Mutex::new(Vec::new()));
        let store = Arc::clone(&received);
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Raw(bytes) = body {
                store.lock().expect("lock").push(bytes);
            }
            Ok(())
        });
        (channel, received)
    }

    #[test]
    fn a_frame_is_the_sequence_number_then_the_text() {
        let frame = output_frame(0x0102_0304, "ção\u{1b}[0m");

        assert_eq!(frame[..4], [4, 3, 2, 1]);
        assert_eq!(&frame[4..], "ção\u{1b}[0m".as_bytes());
    }

    #[test]
    fn output_reaches_the_attached_view_as_raw_bytes_in_order() {
        let channels = OutputChannels::default();
        let (channel, received) = recording_channel();
        channels.attach("a", channel);

        channels.send("a", 1, "one");
        channels.send("a", 2, "two");

        let frames = received.lock().expect("lock");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0], output_frame(1, "one"));
        assert_eq!(frames[1], output_frame(2, "two"));
    }

    #[test]
    fn a_session_with_no_view_attached_drops_nothing_and_fails_nothing() {
        let channels = OutputChannels::default();
        let (channel, received) = recording_channel();
        channels.attach("other", channel);

        channels.send("nobody", 1, "kept by the session instead");

        assert!(received.lock().expect("lock").is_empty());
    }

    #[test]
    fn a_detached_view_receives_nothing_more() {
        let channels = OutputChannels::default();
        let (channel, received) = recording_channel();
        channels.attach("a", channel);
        channels.send("a", 1, "before");

        channels.reset_session("a");
        channels.send("a", 2, "after");

        assert_eq!(received.lock().expect("lock").len(), 1);
    }

    #[test]
    fn a_view_that_attaches_again_replaces_the_one_before() {
        let channels = OutputChannels::default();
        let (first, first_received) = recording_channel();
        let (second, second_received) = recording_channel();
        channels.attach("a", first);
        channels.attach("a", second);

        channels.send("a", 1, "x");

        assert!(first_received.lock().expect("lock").is_empty());
        assert_eq!(second_received.lock().expect("lock").len(), 1);
    }

    #[test]
    fn a_view_whose_page_is_gone_is_forgotten() {
        let channels = OutputChannels::default();
        let channel = Channel::new(|_| Err(tauri::Error::WebviewNotFound));
        channels.attach("a", channel);

        channels.send("a", 1, "x");

        assert!(!channels.is_attached("a"));
        assert!(channels.attached_window("a").is_none());
    }

    #[test]
    fn only_the_owner_window_can_attach_and_a_new_attach_revokes_the_old_one() {
        let channels = OutputChannels::default();
        let (main_channel, main_received) = recording_channel();
        let (second_channel, second_received) = recording_channel();

        let first = channels
            .attach_exclusive("s", "main", "main", main_channel)
            .expect("main attach");
        let second = channels
            .attach_exclusive("s", "work-a", "work-a", second_channel)
            .expect("transfer attach");

        assert!(second > first);
        assert_eq!(channels.attached_window("s").as_deref(), Some("work-a"));
        assert_eq!(channels.generation("s"), second);

        let (third, _) = recording_channel();
        assert!(matches!(
            channels.attach_exclusive("s", "main", "work-a", third),
            Err(LeaseError::NotOwner { .. })
        ));
        assert_eq!(channels.attached_window("s").as_deref(), Some("work-a"));

        channels.send("s", 1, "after");
        assert!(main_received.lock().expect("lock").is_empty());
        assert_eq!(second_received.lock().expect("lock").len(), 1);
    }

    #[test]
    fn a_stale_detach_does_not_remove_the_new_generation() {
        let channels = OutputChannels::default();
        let (first_channel, first_received) = recording_channel();
        let (second_channel, second_received) = recording_channel();
        let first = channels
            .attach_exclusive("s", "main", "main", first_channel)
            .expect("attach");
        let second = channels
            .attach_exclusive("s", "main", "main", second_channel)
            .expect("re-attach");

        assert!(!channels.detach_if("s", "main", first));
        assert!(channels.is_attached("s"));
        assert!(channels.detach_if("s", "main", second));
        assert!(!channels.is_attached("s"));

        channels.send("s", 1, "gone");
        assert!(first_received.lock().expect("lock").is_empty());
        assert!(second_received.lock().expect("lock").is_empty());
    }

    #[test]
    fn write_and_resize_are_refused_for_another_window_or_after_ownership_moves() {
        let channels = OutputChannels::default();
        let (channel, _) = recording_channel();
        channels
            .attach_exclusive("s", "main", "main", channel)
            .expect("attach");

        assert!(channels.authorize_control("s", "work-a", "main").is_err());
        assert!(channels.authorize_control("s", "main", "main").is_ok());

        // The claim moved to work-a: main's stale attachment is revoked and it cannot control.
        assert!(channels.authorize_control("s", "main", "work-a").is_err());
        assert!(!channels.is_attached("s"));
        assert!(channels.authorize_control("s", "work-a", "work-a").is_ok());
    }

    #[test]
    fn closing_a_window_releases_only_its_attachments_and_keeps_sessions() {
        let channels = Arc::new(OutputChannels::default());
        let (main_channel, main_received) = recording_channel();
        let (other_channel, other_received) = recording_channel();
        channels
            .attach_exclusive("a", "main", "main", main_channel)
            .expect("a");
        channels
            .attach_exclusive("b", "work-1", "work-1", other_channel)
            .expect("b");

        assert_eq!(channels.release_window("work-1"), 1);
        assert!(channels.is_attached("a"));
        assert!(!channels.is_attached("b"));
        assert_eq!(channels.attached_window("a").as_deref(), Some("main"));

        channels.send("a", 1, "still here");
        channels.send("b", 1, "kept for replay");
        assert_eq!(main_received.lock().expect("lock").len(), 1);
        assert!(other_received.lock().expect("lock").is_empty());
    }

    #[test]
    fn resetting_a_session_keeps_the_next_attach_exclusive() {
        let channels = OutputChannels::default();
        let (old_channel, old_received) = recording_channel();
        let old = channels
            .attach_exclusive("s", "main", "main", old_channel)
            .expect("attach");
        channels.reset_session("s");

        let (new_channel, new_received) = recording_channel();
        let new = channels
            .attach_exclusive("s", "main", "main", new_channel)
            .expect("reattach after restore");
        assert!(new > old);
        assert!(!channels.detach_if("s", "main", old));
        channels.send("s", 1, "fresh");
        assert!(old_received.lock().expect("lock").is_empty());
        assert_eq!(new_received.lock().expect("lock").len(), 1);
    }
}
