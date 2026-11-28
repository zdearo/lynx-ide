//! Who acts on an agent's tab right now, and what the person does while they hold it. The person
//! takes the tab to do something by hand, such as signing in, and gives it back; while they hold it
//! the agent is refused, and when it comes back the agent must read the page again before it acts.
//! Once the person has typed, navigated or taken the page, the agent reads nothing from it until it
//! navigates to a page of its own choosing, or the person shares the page.

use serde::{Deserialize, Serialize};
use specta::Type;

use super::demonstration::{Recording, Script, Step, Target};

/// Who may act on a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Holder {
    #[default]
    Agent,
    Person,
}

/// The control of one page, and what the agent has to learn before it acts again.
#[derive(Debug, Default)]
pub struct PageControl {
    holder: Holder,
    /// The person gave the page back, and the agent has not read it since.
    returned: bool,
    /// Counts the person's holds of the page, so a late answer about one hold never reaches another.
    holds: u64,
    /// The agent may not read the page: the person typed, navigated or took it, and neither the
    /// agent navigated to a page of its own choosing nor the person shared the page since.
    touched: bool,
    /// The agent asked for a page load that has not begun yet.
    agent_load: bool,
    /// The recording the person started, while they keep it going.
    recording: Option<Recording>,
    /// The last recording they stopped, waiting for them to review and save it or discard it.
    draft: Option<Script>,
}

impl PageControl {
    pub fn holder(&self) -> Holder {
        self.holder
    }

    /// Gives the page to the person, and starts a new hold. False when they already hold it.
    pub fn take(&mut self) -> bool {
        let taken = self.holder == Holder::Agent;
        if taken {
            self.holder = Holder::Person;
            self.holds += 1;
        }
        taken
    }

    /// Gives the page back to the agent. A recording still running is discarded, a stopped draft
    /// stays for review. False when it was not the person's.
    pub fn give_back(&mut self) -> bool {
        let given = self.holder == Holder::Person;
        if given {
            self.holder = Holder::Agent;
            self.returned = true;
            self.recording = None;
        }
        given
    }

    /// Starts recording what the person does on this hold, from `address`. False unless they hold
    /// the page.
    pub fn start_recording(&mut self, address: String) -> bool {
        if self.holder != Holder::Person {
            return false;
        }
        let hold = self.holds;
        self.recording
            .get_or_insert_with(|| Recording::started_at(address, hold));
        true
    }

    /// Stops the recording: what it kept becomes the draft to review.
    pub fn stop_recording(&mut self) {
        if let Some(recording) = self.recording.take() {
            self.draft = Some(recording.finish());
        }
    }

    /// Drops the recording and the draft.
    pub fn discard_recording(&mut self) {
        self.recording = None;
        self.draft = None;
    }

    /// Keeps one step of what the person does, while they record. Returns where it was kept, so
    /// the page's answer about it can be filled in later.
    pub fn record(&mut self, step: Step) -> Option<(u64, usize)> {
        if self.holder != Holder::Person {
            return None;
        }
        let holds = self.holds;
        let recording = self.recording.as_mut()?;
        recording.push(step).map(|index| (holds, index))
    }

    /// Fills in what the person clicked at a place the recording kept, in the hold that kept it.
    pub fn set_target(&mut self, at: (u64, usize), target: Target) {
        let (hold, index) = at;
        if let Some(recording) = self.recording.as_mut() {
            recording.set_target(hold, index, target.clone());
        }
        if let Some(draft) = self.draft.as_mut() {
            draft.set_target(hold, index, target);
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// The draft of the last recording stopped, for the person to review.
    pub fn draft(&self) -> Option<&Script> {
        self.draft.as_ref()
    }

    /// The person typed, pressed a key or edited in the page.
    pub fn typed_by_person(&mut self) {
        self.touched = true;
    }

    /// The person shares the page's state with the agent, so it may read the page again.
    pub fn share(&mut self) {
        self.touched = false;
    }

    /// The agent asked for a page load. The next load to begin is its own.
    pub fn expect_agent_load(&mut self) {
        self.agent_load = true;
    }

    /// The agent's page load is over, or never began: no later load is its own.
    pub fn agent_load_done(&mut self) {
        self.agent_load = false;
    }

    /// A page load began. A load the agent asked for lets it read the page again. A load the person
    /// caused while they hold the page keeps it private: the new page may show what they sent.
    pub fn loaded(&mut self) {
        if std::mem::take(&mut self.agent_load) {
            self.touched = false;
        } else if self.holder == Holder::Person {
            self.touched = true;
        }
    }

    /// Whether the agent may not read the page now. Everything but navigating it is refused then.
    pub fn hides_values(&self) -> bool {
        self.touched
    }

    /// True once after the person gave the page back: the agent reads the page again first.
    pub fn take_returned(&mut self) -> bool {
        std::mem::take(&mut self.returned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_holds_a_page_until_the_person_takes_it() {
        let mut control = PageControl::default();
        assert_eq!(control.holder(), Holder::Agent);
        assert!(control.take());
        assert_eq!(control.holder(), Holder::Person);
        assert!(!control.take(), "taking it again changes nothing");
    }

    #[test]
    fn giving_back_returns_the_page_and_the_agent_is_told_once() {
        let mut control = PageControl::default();
        assert!(!control.give_back(), "the agent holds it already");
        control.take();
        assert!(control.give_back());
        assert_eq!(control.holder(), Holder::Agent);
        assert!(control.take_returned());
        assert!(!control.take_returned(), "the agent is told once");
    }

    #[test]
    fn taking_the_page_records_nothing_until_the_person_starts_recording() {
        let mut control = PageControl::default();
        control.take();
        assert!(control.record(Step::Click(None)).is_none());
        assert!(!control.is_recording());
        assert!(control.draft().is_none());
    }

    #[test]
    fn recording_starts_only_while_the_person_holds_the_page() {
        let mut control = PageControl::default();
        assert!(
            !control.start_recording("https://example.com/".to_owned()),
            "the agent holds it"
        );
        control.take();
        assert!(control.start_recording("https://example.com/".to_owned()));
        assert!(control.is_recording());
    }

    #[test]
    fn a_stopped_recording_is_a_draft_and_giving_back_discards_only_a_running_one() {
        let mut control = PageControl::default();
        control.take();
        control.start_recording("https://example.com/".to_owned());
        control.record(Step::Click(None));
        control.stop_recording();
        assert!(control.draft().is_some());

        control.take();
        control.start_recording("https://example.com/".to_owned());
        control.record(Step::Typing);
        control.give_back();
        assert!(!control.is_recording(), "the running one is discarded");
        let text = control
            .draft()
            .expect("the stopped draft stays")
            .to_markdown();
        assert!(text.contains("2. Click\n"), "{text}");
        assert!(!text.contains("Type (text not kept)"), "{text}");
    }

    #[test]
    fn discarding_drops_the_draft_too() {
        let mut control = PageControl::default();
        control.take();
        control.start_recording("https://example.com/".to_owned());
        control.stop_recording();
        control.discard_recording();
        assert!(control.draft().is_none());
    }

    #[test]
    fn what_the_person_typed_keeps_the_page_private_until_the_agent_navigates_it() {
        let mut control = PageControl::default();
        control.typed_by_person();
        assert!(control.hides_values());
        control.loaded();
        assert!(
            control.hides_values(),
            "a load the agent did not ask for keeps it private"
        );
        control.expect_agent_load();
        control.loaded();
        assert!(
            !control.hides_values(),
            "the agent's own load gives it back"
        );
    }

    #[test]
    fn a_page_the_person_navigated_while_holding_it_stays_private() {
        let mut control = PageControl::default();
        control.take();
        control.loaded();
        assert!(control.hides_values());
    }

    #[test]
    fn sharing_the_page_gives_it_back_to_the_agent() {
        let mut control = PageControl::default();
        control.typed_by_person();
        control.share();
        assert!(!control.hides_values());
    }

    #[test]
    fn an_agent_load_that_never_began_does_not_clear_a_later_load() {
        let mut control = PageControl::default();
        control.typed_by_person();
        control.expect_agent_load();
        control.agent_load_done();
        control.loaded();
        assert!(control.hides_values());
    }

    #[test]
    fn a_late_answer_only_fills_the_step_of_its_own_hold() {
        let mut control = PageControl::default();
        control.take();
        control.start_recording("https://example.com/".to_owned());
        let at = control.record(Step::Click(None)).unwrap();
        control.stop_recording();
        control.discard_recording();
        control.give_back();
        control.take();
        control.start_recording("https://example.com/".to_owned());
        control.record(Step::Click(None));
        let save = Target {
            role: "button".to_owned(),
            name: Some("Save".to_owned()),
        };
        control.set_target(at, save);
        control.stop_recording();
        let text = control.draft().unwrap().to_markdown();
        assert!(
            !text.contains("Save"),
            "the first hold was discarded and the second has no target: {text}"
        );
    }
}
