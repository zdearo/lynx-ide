//! One live view per terminal session. Every attach gets a new generation and the window label
//! that owns it; controls and detaches are only accepted from that window and generation. A
//! window change revokes the old lease without ending the session, so the next owner starts
//! from the session's full replay.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseHolder {
    pub window: String,
    pub generation: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseError {
    UntrustedWindow(String),
    NotOwner { window: String, owner: String },
    StaleGeneration { expected: u32, got: u32 },
}

impl fmt::Display for LeaseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UntrustedWindow(window) => {
                write!(formatter, "window is not an app window: {window}")
            }
            Self::NotOwner { window, owner } => write!(
                formatter,
                "window {window} does not own this terminal (owner is {owner})"
            ),
            Self::StaleGeneration { expected, got } => {
                write!(
                    formatter,
                    "stale terminal generation {got} (latest is {expected})"
                )
            }
        }
    }
}

impl std::error::Error for LeaseError {}

fn next_generation(current: u32) -> u32 {
    let next = current.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

/// The exclusive attachment of one session to a window. Detached sessions keep their last
/// generation so a late detach or control from an old view cannot affect the next owner.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionLease {
    generation: u32,
    attached: Option<LeaseHolder>,
}

impl SessionLease {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn generation(&self) -> u32 {
        self.generation
    }

    pub fn holder(&self) -> Option<&LeaseHolder> {
        self.attached.as_ref()
    }

    pub fn attached_window(&self) -> Option<&str> {
        self.attached.as_ref().map(|holder| holder.window.as_str())
    }

    /// Attaches `window` as the only live view. A previous holder is revoked by the new
    /// generation; the caller replaces the output channel in the same critical section.
    pub fn attach(&mut self, window: &str, owner: &str) -> Result<u32, LeaseError> {
        if window.is_empty() {
            return Err(LeaseError::UntrustedWindow(window.to_owned()));
        }
        if owner != window {
            let _ = self.revoke_stale(owner);
            return Err(LeaseError::NotOwner {
                window: window.to_owned(),
                owner: owner.to_owned(),
            });
        }
        let _ = self.revoke_other_than(window);
        self.generation = next_generation(self.generation);
        let generation = self.generation;
        self.attached = Some(LeaseHolder {
            window: window.to_owned(),
            generation,
        });
        Ok(generation)
    }

    /// Verifies that `window` is the claimed owner and, when attached, holds the live lease.
    /// A claim that moved away from the attached window revokes that stale attachment first.
    pub fn authorize_control(&mut self, window: &str, owner: &str) -> Result<(), LeaseError> {
        if window.is_empty() {
            return Err(LeaseError::UntrustedWindow(window.to_owned()));
        }
        if owner != window {
            let _ = self.revoke_stale(owner);
            return Err(LeaseError::NotOwner {
                window: window.to_owned(),
                owner: owner.to_owned(),
            });
        }
        let _ = self.revoke_other_than(window);
        Ok(())
    }

    /// Detaches only the exact attachment: a stale cleanup from an older view or another window
    /// never detaches the current one.
    pub fn detach(&mut self, window: &str, generation: u32) -> Result<LeaseHolder, LeaseError> {
        match self.attached.take() {
            Some(holder) if holder.window == window && holder.generation == generation => {
                self.generation = next_generation(self.generation);
                Ok(holder)
            }
            Some(holder) => {
                let expected = holder.generation;
                self.attached = Some(holder);
                Err(LeaseError::StaleGeneration {
                    expected,
                    got: generation,
                })
            }
            None => Err(LeaseError::StaleGeneration {
                expected: self.generation,
                got: generation,
            }),
        }
    }

    /// Revokes the attachment exactly when it still carries `generation`.
    pub fn revoke_generation(&mut self, generation: u32) -> Option<LeaseHolder> {
        if self
            .attached
            .as_ref()
            .is_some_and(|holder| holder.generation == generation)
        {
            let holder = self.attached.take();
            self.generation = next_generation(self.generation);
            holder
        } else {
            None
        }
    }

    /// Revokes an attachment left behind by a window that no longer owns the session.
    pub fn revoke_stale(&mut self, owner: &str) -> Option<LeaseHolder> {
        if self
            .attached
            .as_ref()
            .is_some_and(|holder| holder.window != owner)
        {
            let holder = self.attached.take();
            self.generation = next_generation(self.generation);
            holder
        } else {
            None
        }
    }

    /// Revokes an attachment held by a different window than the one that now owns the session.
    pub fn revoke_other_than(&mut self, window: &str) -> Option<LeaseHolder> {
        if self
            .attached
            .as_ref()
            .is_some_and(|holder| holder.window != window)
        {
            let holder = self.attached.take();
            self.generation = next_generation(self.generation);
            holder
        } else {
            None
        }
    }

    /// Revokes whichever window is attached when `window` closes. Other windows are untouched.
    pub fn release_window(&mut self, window: &str) -> Option<LeaseHolder> {
        if self.attached_window() == Some(window) {
            let holder = self.attached.take();
            self.generation = next_generation(self.generation);
            holder
        } else {
            None
        }
    }

    /// Revokes any attachment before a restart or reconnection keeps the same session id.
    pub fn reset(&mut self) -> Option<LeaseHolder> {
        let holder = self.attached.take();
        self.generation = next_generation(self.generation);
        holder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attach_increments_generation_and_replaces_the_previous_holder() {
        let mut lease = SessionLease::default();
        assert_eq!(lease.attach("main", "main").expect("attach"), 1);
        assert_eq!(lease.attached_window(), Some("main"));

        assert_eq!(lease.attach("main", "main").expect("re-attach"), 2);
        assert_eq!(lease.generation(), 2);
        assert_eq!(lease.holder().expect("holder").generation, 2);
    }

    #[test]
    fn attach_from_a_window_that_does_not_own_the_session_is_refused() {
        let mut lease = SessionLease::default();
        let error = lease.attach("work-a", "main").unwrap_err();
        assert!(matches!(error, LeaseError::NotOwner { .. }));
        assert!(lease.holder().is_none());

        lease.attach("main", "main").expect("attach");
        let error = lease.attach("work-a", "work-b").unwrap_err();
        assert!(matches!(error, LeaseError::NotOwner { .. }));
        // The claim moved to work-b, so the old main attachment is stale and revoked.
        assert!(lease.holder().is_none());
    }

    #[test]
    fn moving_the_claim_revokes_the_stale_attachment_on_control() {
        let mut lease = SessionLease::default();
        lease.attach("main", "main").expect("attach");

        let error = lease.authorize_control("main", "work-a").unwrap_err();
        assert!(matches!(error, LeaseError::NotOwner { .. }));
        assert!(lease.holder().is_none());
        assert_eq!(lease.generation(), 2);

        lease
            .authorize_control("work-a", "work-a")
            .expect("new owner");
        let generation = lease.attach("work-a", "work-a").expect("attach");
        assert_eq!(generation, 3);
    }

    #[test]
    fn stale_detach_never_detaches_a_newer_attachment_or_another_window() {
        let mut lease = SessionLease::default();
        let first = lease.attach("main", "main").expect("attach");
        let second = lease.attach("work-a", "work-a").expect("transfer");

        assert!(lease.detach("main", first).is_err());
        assert_eq!(lease.attached_window(), Some("work-a"));
        assert_eq!(lease.holder().expect("holder").generation, second);

        assert!(lease.detach("work-a", first).is_err());
        assert_eq!(lease.attached_window(), Some("work-a"));

        lease.detach("work-a", second).expect("own detach");
        assert!(lease.holder().is_none());
    }

    #[test]
    fn releasing_a_closed_window_leaves_other_attachments_alone() {
        let mut first = SessionLease::default();
        first.attach("main", "main").expect("attach");
        let mut second = SessionLease::default();
        second.attach("work-1", "work-1").expect("attach");

        assert!(first.release_window("work-1").is_none());
        assert_eq!(first.attached_window(), Some("main"));
        assert!(second.release_window("work-1").is_some());
        assert!(second.holder().is_none());
    }

    #[test]
    fn reset_invalidates_the_old_generation_for_reconnection() {
        let mut lease = SessionLease::default();
        let old = lease.attach("main", "main").expect("attach");
        lease.reset();
        let new = lease.attach("main", "main").expect("reconnect attach");
        assert!(new > old);
        assert!(lease.detach("main", old).is_err());
        assert_eq!(lease.attached_window(), Some("main"));
    }
}
