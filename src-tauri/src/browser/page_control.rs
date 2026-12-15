//! Who acts on an agent's tab right now, and what the person does while they hold it. The person
//! takes the tab to do something by hand, such as signing in, and gives it back; while they hold it
//! the agent is refused, and when it comes back the agent must read the page again before it acts.
//! Once the person has typed, navigated or taken the page, the agent reads nothing from it until it
//! navigates to a page of its own choosing, or the person shares the page.

use serde::{Deserialize, Serialize};
use specta::Type;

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
    /// The agent may not read the page: the person typed, navigated or took it, and neither the
    /// agent navigated to a page of its own choosing nor the person shared the page since.
    touched: bool,
    /// The agent asked for a page load that has not begun yet.
    agent_load: bool,
}

impl PageControl {
    pub fn holder(&self) -> Holder {
        self.holder
    }

    /// Gives the page to the person, starts a new hold and keeps it private from the agent.
    /// False when they already hold it.
    pub fn take(&mut self) -> bool {
        let taken = self.holder == Holder::Agent;
        if taken {
            self.holder = Holder::Person;
            self.touched = true;
            self.agent_load = false;
        }
        taken
    }

    /// Gives the page back to the agent. False when it was not the person's.
    pub fn give_back(&mut self) -> bool {
        let given = self.holder == Holder::Person;
        if given {
            self.holder = Holder::Agent;
            self.returned = true;
        }
        given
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
    fn takeover_keeps_the_page_private_even_if_an_earlier_agent_load_finishes() {
        let mut control = PageControl::default();
        control.expect_agent_load();
        assert!(control.take());
        assert!(control.hides_values());
        assert!(control.give_back());
        control.loaded();
        assert!(control.hides_values());
        control.share();
        assert!(!control.hides_values());
        assert!(control.take());
        assert!(control.give_back());
        assert!(control.hides_values());
        control.expect_agent_load();
        control.loaded();
        assert!(!control.hides_values());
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
}
