//! The questions between members, as the team shows them. A question carries a mark, and only an answer that starts
//! with that mark closes it: with two questions open to one member, a report that carries neither mark answers neither.
//! What a question shows is its state; a waiting one whose target waits for a person is shown as that, from the
//! target's terminal, and nothing else is read from a terminal.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::agents::activity::AgentStatus;
use crate::team::team_model::{QueryState, TeamQuery};

/// The mark that ties an answer to its question: `q-` and the first eight characters of the question's id.
pub fn query_mark(id: &str) -> String {
    format!("q-{}", id.chars().take(8).collect::<String>())
}

/// The question as it is typed into the target: the text, then the mark its answer must start with.
pub fn typed_question(text: &str, id: &str) -> String {
    format!(
        "{text}\n\n[{mark}] Answer with lynx_report, and start the summary with [{mark}] so your team knows which question it answers.",
        mark = query_mark(id)
    )
}

/// The waiting question a summary answers: the one whose mark the summary carries. A summary with no mark, or only the
/// mark of a question that does not wait, answers none.
pub fn answered_by<'a>(waiting: &'a [TeamQuery], summary: &str) -> Option<&'a TeamQuery> {
    waiting
        .iter()
        .find(|query| summary.contains(&query_mark(&query.id)))
}

/// The request for an answer, typed once into a target whose turn ended without a report. It names the marks, so the
/// answer can be matched; it starts no new task.
pub fn report_request(waiting: &[TeamQuery]) -> String {
    let marks: Vec<String> = waiting
        .iter()
        .map(|query| format!("[{}]", query_mark(&query.id)))
        .collect();
    format!(
        "Your team is waiting for an answer to {}. If you have it, send it now with lynx_report, starting the summary with the mark of that question. If you do not, say so in one line with lynx_report.",
        marks.join(", ")
    )
}

/// What a question shows on the team's map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum QueryDisplay {
    Waiting,
    /// Waiting, and the target waits for a person in its terminal.
    NeedsYou,
    Answered,
    EndedWithoutAnswer,
}

pub fn display_of(state: QueryState, target: Option<AgentStatus>) -> QueryDisplay {
    match state {
        QueryState::Answered => QueryDisplay::Answered,
        QueryState::EndedWithoutAnswer => QueryDisplay::EndedWithoutAnswer,
        QueryState::Waiting if target == Some(AgentStatus::NeedsYou) => QueryDisplay::NeedsYou,
        QueryState::Waiting => QueryDisplay::Waiting,
    }
}

/// A question with what it shows now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QueryView {
    pub query: TeamQuery,
    pub display: QueryDisplay,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(id: &str, state: QueryState) -> TeamQuery {
        TeamQuery {
            id: id.to_owned(),
            worktree: "/repo".to_owned(),
            asker_id: "a".to_owned(),
            target_id: "t".to_owned(),
            state,
            question: "?".to_owned(),
            answer: None,
            report_asked: false,
            created_at: 1,
            answered_at: None,
        }
    }

    #[test]
    fn the_typed_question_carries_the_mark_its_answer_must_start_with() {
        let typed = typed_question("Qual o título?", "1a2b3c4d-5e6f");

        assert!(typed.starts_with("Qual o título?"));
        assert!(typed.contains("[q-1a2b3c4d]"));
    }

    #[test]
    fn with_two_questions_open_an_answer_belongs_to_the_one_it_marks() {
        let waiting = vec![
            query("11111111-x", QueryState::Waiting),
            query("22222222-y", QueryState::Waiting),
        ];

        let second = answered_by(&waiting, "[q-22222222] O título é Guia.");
        assert_eq!(second.map(|query| query.id.as_str()), Some("22222222-y"));
    }

    #[test]
    fn an_answer_with_no_mark_or_with_a_closed_question_answers_none() {
        let waiting = vec![query("11111111-x", QueryState::Waiting)];

        assert!(answered_by(&waiting, "O título é Guia.").is_none());
        assert!(answered_by(&waiting, "[q-99999999] outro").is_none());
    }

    #[test]
    fn the_request_names_every_open_mark_once() {
        let waiting = vec![
            query("11111111-x", QueryState::Waiting),
            query("22222222-y", QueryState::Waiting),
        ];
        let request = report_request(&waiting);

        assert!(request.contains("[q-11111111], [q-22222222]"));
        assert_eq!(request.matches("lynx_report").count(), 2);
    }

    #[test]
    fn a_waiting_question_whose_target_waits_for_a_person_shows_needs_you() {
        assert_eq!(
            display_of(QueryState::Waiting, Some(AgentStatus::NeedsYou)),
            QueryDisplay::NeedsYou
        );
        assert_eq!(
            display_of(QueryState::Waiting, Some(AgentStatus::Working)),
            QueryDisplay::Waiting
        );
        assert_eq!(
            display_of(QueryState::Answered, Some(AgentStatus::NeedsYou)),
            QueryDisplay::Answered,
            "an answered question is never shown as waiting for a person"
        );
        assert_eq!(
            display_of(QueryState::EndedWithoutAnswer, None),
            QueryDisplay::EndedWithoutAnswer
        );
    }
}
