//! The team's changes. Each one reads the team, checks the rules, and writes in one transaction. A lock
//! lets one change at a time, so two requests cannot both pass a check that the other one breaks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::agents::harness::{HarnessId, harness_label, harness_name};
use crate::changes::turn_changes::TurnChanges;
use crate::database::Database;

use super::team_error::TeamError;
use super::team_model::TeamQuery;
use super::team_model::{
    DispatchState, MessageKind, NewTeamMember, TaskState, TeamExchange, TeamMember, TeamMemberKind,
    TeamMessage, TeamPair, TeamSnapshot,
};
use super::team_rules::{
    check_agent_only, check_bot_id, check_bot_join, check_dependencies, check_exchange,
    check_has_orchestrator, check_orchestrator_off, check_pair, check_parent, check_role_change,
    check_session_free, check_task_pending, clean_key, clean_role, clean_session_id, clean_text,
    clean_worktree, member_of, orchestrators_above,
};
use super::team_store::{
    answer_query_row, clear_tasks_of, end_query_row, insert_exchange, insert_member,
    insert_message, insert_pair, insert_query, insert_turn_changes, mark_message_read,
    mark_report_asked_row, mark_unread, queries_of_worktree, query_row, remove_member, remove_pair,
    replace_dependencies, reports_started_by, set_dispatch_state_row, set_task_state_row,
    start_worker_row, take_unread_messages, take_unread_reports, turn_changes_text,
    update_expanded, update_member, update_session, waiting_queries_of,
};
use super::team_work::{self, TeamWork};

/// A member of a batch as it is planned: the member, what it waits for by key or id, and its key.
struct PlannedMember {
    member: TeamMember,
    waits_for: Vec<String>,
    key: Option<String>,
}

const MAX_ROLE_PROMPT_CHARS: usize = 4_000;
const MAX_NOTE_NAME_CHARS: usize = 60;
const MAX_NOTE_CHARS: usize = 20_000;

fn clean_note(name: &str, content: &str) -> Result<String, TeamError> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NOTE_NAME_CHARS
        || content.chars().count() > MAX_NOTE_CHARS
    {
        return Err(TeamError::InvalidNote);
    }
    Ok(name.to_owned())
}

pub struct TeamService {
    database: Arc<Database>,
    /// Whether a bot id names a bot that exists. The app gives it the bots folder check.
    bot_exists: Box<dyn Fn(&str) -> bool + Send + Sync>,
    /// Held for each read and change, so a change never checks a team another change is writing.
    turns: Mutex<()>,
}

impl TeamService {
    pub fn new(
        database: Arc<Database>,
        bot_exists: Box<dyn Fn(&str) -> bool + Send + Sync>,
    ) -> Self {
        Self {
            database,
            bot_exists,
            turns: Mutex::new(()),
        }
    }

    fn turn(&self) -> MutexGuard<'_, ()> {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A bot joins a team only while it exists. Asked under the turn, so a bot deleted meanwhile is refused.
    fn check_bot(&self, bot_id: &str) -> Result<(), TeamError> {
        check_bot_id(bot_id)?;
        if (self.bot_exists)(bot_id) {
            Ok(())
        } else {
            Err(TeamError::UnknownBot)
        }
    }

    /// Every worktree's members and lines, read in one turn so they belong together.
    pub fn snapshot(&self) -> Result<TeamSnapshot, TeamError> {
        let _turn = self.turn();
        let mut members = self.database.team_members()?;
        let mut last = self.database.last_messages()?;
        for member in &mut members {
            member.last_message = last.remove(&member.id);
        }
        Ok(TeamSnapshot {
            members,
            pairs: self.database.team_pairs()?,
            notes: self.database.team_notes()?,
            note_links: self.database.team_note_links()?,
        })
    }

    /// Every member of every worktree's team, read under the turn.
    pub fn member(&self, id: &str) -> Result<TeamMember, TeamError> {
        let _turn = self.turn();
        member_of(&self.database.team_members()?, id).cloned()
    }

    pub fn role_selection(&self, member: &str) -> Result<Option<(String, String)>, TeamError> {
        Ok(self.database.approved_role(member)?)
    }

    pub fn set_role_profile(
        &self,
        member: &str,
        selection: Option<(&str, &str)>,
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        check_agent_only(member_of(&members, member)?)?;
        Ok(self.database.save_role_selection(member, selection)?)
    }

    pub fn members(&self) -> Result<Vec<TeamMember>, TeamError> {
        let _turn = self.turn();
        Ok(self.database.team_members()?)
    }

    /// Adds a member to its worktree's team. An agent may start under an orchestrator of that worktree; without
    /// one it is the root of a new tree and gets no task. A bot joins as an orchestrator.
    pub fn add_member(&self, input: NewTeamMember) -> Result<TeamMember, TeamError> {
        let mut added = self.add_members(vec![input])?;
        Ok(added.remove(0))
    }

    /// The member a terminal session of `worktree` belongs to: the member that holds the session already, or a new
    /// one for it. The team takes a session nobody gave a member to, such as one a restart brought back.
    pub fn adopt_session(
        &self,
        session_id: &str,
        worktree: &str,
        harness: Option<HarnessId>,
    ) -> Result<TeamMember, TeamError> {
        let _turn = self.turn();
        let worktree = clean_worktree(worktree)?;
        let held = self
            .database
            .team_members()?
            .into_iter()
            .find(|member| member.session_id.as_deref() == Some(session_id));
        if let Some(held) = held {
            return if held.worktree == worktree {
                Ok(held)
            } else {
                Err(TeamError::SessionTaken)
            };
        }
        // A shell's member is named "Shell"; an agent's takes the name the screen shows for the agent.
        let role = harness.map_or("Shell", harness_label).to_owned();
        let mut added = self.add_members_locked(
            vec![NewTeamMember::Agent {
                role,
                harness,
                parent_id: None,
                orchestrator: false,
                task: String::new(),
                acceptance: String::new(),
                depends_on: Vec::new(),
                worktree,
                session_id: Some(session_id.to_owned()),
                key: None,
                start_when_released: false,
            }],
            None,
        )?;
        Ok(added.remove(0))
    }

    /// Adds members to one worktree's team, or to several, as one change. The whole batch is checked first: a member
    /// may wait for a member of the batch by its key, and a bad key, a cycle or a bad member writes nothing.
    /// Returns the members in the order they were given.
    pub fn add_members(&self, inputs: Vec<NewTeamMember>) -> Result<Vec<TeamMember>, TeamError> {
        self.add_members_from(inputs, None)
    }

    pub fn add_members_from(
        &self,
        inputs: Vec<NewTeamMember>,
        origin: Option<&str>,
    ) -> Result<Vec<TeamMember>, TeamError> {
        let _turn = self.turn();
        self.add_members_locked(inputs, origin)
    }

    /// `add_members` for a caller that already holds the turn.
    fn add_members_locked(
        &self,
        inputs: Vec<NewTeamMember>,
        origin: Option<&str>,
    ) -> Result<Vec<TeamMember>, TeamError> {
        let existing = self.database.team_members()?;
        // The team as it stands, with the batch members built so far, so each check sees the ones before it.
        let mut members = existing.clone();
        let mut batch: Vec<PlannedMember> = Vec::with_capacity(inputs.len());
        for input in inputs {
            let planned = self.plan_member(&members, input)?;
            if let Some(key) = &planned.key
                && batch.iter().any(|other| other.key.as_ref() == Some(key))
            {
                return Err(TeamError::DuplicateKey);
            }
            members.push(planned.member.clone());
            batch.push(planned);
        }

        // A reference is a key of the batch when one matches, and otherwise the id of a member already in the team.
        let ids_by_key: HashMap<String, String> = batch
            .iter()
            .filter_map(|planned| {
                planned
                    .key
                    .as_ref()
                    .map(|key| (key.clone(), planned.member.id.clone()))
            })
            .collect();
        let waits_for: Vec<Vec<String>> = batch
            .iter()
            .map(|planned| {
                planned
                    .waits_for
                    .iter()
                    .map(|reference| {
                        ids_by_key
                            .get(reference)
                            .cloned()
                            .unwrap_or_else(|| reference.clone())
                    })
                    .collect()
            })
            .collect();
        // The lines of the team and of the batch: a cycle through any of them is refused.
        let edges: Vec<(String, String)> = existing
            .iter()
            .flat_map(|member| {
                member
                    .depends_on
                    .iter()
                    .map(|on| (member.id.clone(), on.clone()))
            })
            .chain(batch.iter().zip(&waits_for).flat_map(|(planned, ids)| {
                ids.iter().map(|on| (planned.member.id.clone(), on.clone()))
            }))
            .collect();
        for (planned, ids) in batch.iter().zip(&waits_for) {
            check_dependencies(&members, &edges, &planned.member, ids)?;
        }

        let written: Vec<TeamMember> = batch
            .into_iter()
            .zip(&waits_for)
            .map(|(planned, ids)| TeamMember {
                depends_on: ids.clone(),
                ..planned.member
            })
            .collect();
        // A member shows on the map only when every orchestrator above it is open, so they open with it.
        let opened: Vec<String> = written
            .iter()
            .flat_map(|member| orchestrators_above(&members, member))
            .collect();
        self.database.team_transaction(|connection| {
            for member in &written {
                insert_member(connection, member)?;
                if let Some(origin) = origin {
                    team_work::set_initial_origin(connection, &member.id, origin)?;
                }
            }
            for member in &written {
                replace_dependencies(connection, &member.id, &member.depends_on)?;
            }
            for id in &opened {
                update_expanded(connection, id, true)?;
            }
            Ok(())
        })?;
        Ok(written)
    }

    /// Checks one member of a batch against the team and the batch members before it, and builds it. What it waits
    /// for is checked by `add_members`, once every key of the batch is known.
    fn plan_member(
        &self,
        members: &[TeamMember],
        input: NewTeamMember,
    ) -> Result<PlannedMember, TeamError> {
        let (mut member, waits_for, key) = match input {
            NewTeamMember::Agent {
                role,
                harness,
                parent_id,
                orchestrator,
                task,
                acceptance,
                depends_on,
                worktree,
                session_id,
                key,
                start_when_released,
            } => {
                let mut member = TeamMember {
                    harness,
                    orchestrator,
                    start_when_released,
                    session_id: session_id.as_deref().map(clean_session_id).transpose()?,
                    ..blank_member(
                        clean_worktree(&worktree)?,
                        TeamMemberKind::Agent,
                        clean_role(&role)?,
                    )
                };
                // A session belongs to one member at most, so a session another member holds is refused.
                if let Some(session_id) = &member.session_id {
                    check_session_free(members, session_id, None)?;
                }
                // A member with no orchestrator keeps no task, so the task is only read with a parent.
                let mut waits_for = Vec::new();
                if let Some(parent_id) = parent_id {
                    check_parent(members, &member, &parent_id)?;
                    member.task = clean_text(&task)?;
                    member.acceptance = clean_text(&acceptance)?;
                    member.parent_id = Some(parent_id);
                    member.task_state = Some(TaskState::Pending);
                    waits_for = depends_on;
                }
                let key = key.as_deref().map(clean_key).transpose()?;
                (member, waits_for, key)
            }
            NewTeamMember::Bot {
                bot_id,
                role,
                worktree,
            } => {
                let worktree = clean_worktree(&worktree)?;
                self.check_bot(&bot_id)?;
                check_bot_join(members, &worktree, &bot_id)?;
                let member = TeamMember {
                    bot_id: Some(bot_id),
                    orchestrator: true,
                    ..blank_member(worktree, TeamMemberKind::Bot, clean_role(&role)?)
                };
                (member, Vec::new(), None)
            }
        };
        // A root orchestrator opens its branch; anything else starts closed.
        member.expanded = member.orchestrator && member.parent_id.is_none();
        Ok(PlannedMember {
            member,
            waits_for,
            key,
        })
    }

    /// Keeps a question or an answer between two members of one worktree's team, with who sent it and who receives it.
    pub fn add_exchange(&self, exchange: &TeamExchange) -> Result<(), TeamError> {
        let _turn = self.turn();
        check_exchange(&self.database.team_members()?, exchange)?;
        self.database
            .team_transaction(|connection| insert_exchange(connection, exchange))?;
        Ok(())
    }

    /// The questions and answers a member sent or received, oldest first. Reading them does not mark them read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn exchanges_of(&self, member_id: &str) -> Result<Vec<TeamExchange>, TeamError> {
        let _turn = self.turn();
        Ok(self.database.exchanges_of(member_id)?)
    }

    /// Marks one message read, so the next check does not repeat it.
    pub fn mark_message_read(&self, message_id: &str) -> Result<(), TeamError> {
        let _turn = self.turn();
        self.database
            .team_transaction(|connection| mark_message_read(connection, message_id))?;
        Ok(())
    }

    /// Opens or closes a member's branch in the team tree. The screen reads it back from the snapshot.
    pub fn set_expanded(&self, member_id: &str, expanded: bool) -> Result<(), TeamError> {
        let _turn = self.turn();
        member_of(&self.database.team_members()?, member_id)?;
        self.database
            .team_transaction(|connection| update_expanded(connection, member_id, expanded))?;
        Ok(())
    }

    /// Puts a member under an orchestrator, or under no one. Leaving the orchestrator clears the member's task
    /// and what it waits for, and drops a line between the two: they already talk through the tree.
    pub fn set_parent(&self, member_id: &str, parent_id: Option<&str>) -> Result<(), TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        let mut member = member_of(&members, member_id)?.clone();
        let previous_parent = member.parent_id.clone();
        let (tree_line, waits_for) = match parent_id {
            Some(parent_id) => {
                check_parent(&members, &member, parent_id)?;
                member.parent_id = Some(parent_id.to_owned());
                member.task_state.get_or_insert(TaskState::Pending);
                (Some(TeamPair::between(member_id, parent_id)), None)
            }
            None => {
                member.parent_id = None;
                member.task.clear();
                member.acceptance.clear();
                member.task_state = None;
                (None, Some(Vec::new()))
            }
        };
        self.database.team_transaction(|connection| {
            if member.parent_id != previous_parent {
                team_work::archive_assignment(connection, member_id)?;
                team_work::rotate_assignment(connection, member_id, &new_id(), None)?;
            }
            update_member(connection, &member)?;
            if let Some(waits_for) = &waits_for {
                replace_dependencies(connection, member_id, waits_for)?;
            }
            match &tree_line {
                Some(pair) => remove_pair(connection, pair),
                None => Ok(()),
            }
        })?;
        Ok(())
    }

    /// Sets what a member waits for. Only a member under an orchestrator, whose task has not started, has any.
    pub fn set_dependencies(
        &self,
        member_id: &str,
        depends_on: &[String],
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        let member = member_of(&members, member_id)?;
        check_has_orchestrator(member)?;
        check_task_pending(member)?;
        let edges = other_edges(&members, member_id);
        check_dependencies(&members, &edges, member, depends_on)?;
        self.database.team_transaction(|connection| {
            replace_dependencies(connection, member_id, depends_on)
        })?;
        Ok(())
    }

    /// Makes a member an orchestrator, or takes that away. A member with members under it keeps it, and a
    /// bot always keeps it.
    pub fn set_orchestrator(&self, member_id: &str, on: bool) -> Result<(), TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        let mut member = member_of(&members, member_id)?.clone();
        if !on {
            check_orchestrator_off(&members, member_id)?;
        }
        member.orchestrator = on;
        self.database
            .team_transaction(|connection| update_member(connection, &member))?;
        Ok(())
    }

    /// Gives an agent a new role. A bot keeps its name.
    pub fn set_role(&self, member_id: &str, role: &str) -> Result<(), TeamError> {
        let _turn = self.turn();
        let mut member = member_of(&self.database.team_members()?, member_id)?.clone();
        check_role_change(&member)?;
        member.role = clean_role(role)?;
        self.database
            .team_transaction(|connection| update_member(connection, &member))?;
        Ok(())
    }

    /// Sets the task and the "done when" line. Only a member with an orchestrator above it has them.
    pub fn set_task(&self, member_id: &str, task: &str, acceptance: &str) -> Result<(), TeamError> {
        let _turn = self.turn();
        let mut member = member_of(&self.database.team_members()?, member_id)?.clone();
        check_has_orchestrator(&member)?;
        member.task = clean_text(task)?;
        member.acceptance = clean_text(acceptance)?;
        self.database
            .team_transaction(|connection| update_member(connection, &member))?;
        Ok(())
    }

    /// Gives a member a new task, and sets where it stands. A new task of a worker that is done is how it is reused.
    pub fn retask(
        &self,
        member_id: &str,
        task: &str,
        acceptance: &str,
        state: TaskState,
        origin: &str,
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        let mut member = member_of(&self.database.team_members()?, member_id)?.clone();
        check_has_orchestrator(&member)?;
        member.task = clean_text(task)?;
        member.acceptance = clean_text(acceptance)?;
        member.task_state = Some(state);
        self.database.team_transaction(|connection| {
            team_work::archive_assignment(connection, member_id)?;
            update_member(connection, &member)?;
            team_work::rotate_assignment(connection, member_id, &new_id(), Some(origin))
        })?;
        Ok(())
    }

    /// Reads current and previously assigned work without consuming reports.
    pub fn bot_work(&self, bot: &str, origin: Option<&str>) -> Result<Vec<TeamWork>, TeamError> {
        let _turn = self.turn();
        Ok(team_work::rows(&self.database.lock(), bot, origin)?)
    }

    /// Every role preset as (name, prompt).
    pub fn roles(&self) -> Result<Vec<(String, String)>, TeamError> {
        Ok(self.database.team_roles()?)
    }

    /// The prompt of a role preset, when `name` is one.
    pub fn role_prompt(&self, name: &str) -> Result<Option<String>, TeamError> {
        Ok(self.database.team_role_prompt(name)?)
    }

    /// Creates a role preset, or replaces the prompt of the one with that name.
    pub fn save_role(&self, name: &str, prompt: &str) -> Result<(), TeamError> {
        let name = clean_role(name)?;
        let prompt = prompt.trim();
        if prompt.is_empty() || prompt.chars().count() > MAX_ROLE_PROMPT_CHARS {
            return Err(TeamError::InvalidRolePrompt);
        }
        Ok(self.database.save_team_role(&name, prompt)?)
    }

    pub fn delete_role(&self, name: &str) -> Result<bool, TeamError> {
        Ok(self.database.delete_team_role(name)?)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn note_names(&self, worktree: &str) -> Result<Vec<String>, TeamError> {
        Ok(self.database.team_note_names(worktree)?)
    }

    pub fn note(&self, worktree: &str, name: &str) -> Result<String, TeamError> {
        self.database
            .team_note(worktree, name)?
            .ok_or_else(|| TeamError::NoNote(name.to_owned()))
    }

    /// Resolves a CLI caller to its current node. Neither the node nor its permissions are
    /// taken from tool arguments. A revoked attachment cannot use its old session for a read.
    fn note_caller(
        &self,
        caller: &str,
        bot: Option<&str>,
        worktree: &str,
    ) -> Result<TeamMember, TeamError> {
        self.database
            .team_members()?
            .into_iter()
            .find(|member| {
                member.worktree == worktree
                    && match bot {
                        Some(bot) => {
                            member.kind == TeamMemberKind::Bot
                                && member.bot_id.as_deref() == Some(bot)
                        }
                        None => {
                            member.kind == TeamMemberKind::Agent
                                && member.session_id.as_deref() == Some(caller)
                        }
                    }
            })
            .ok_or(TeamError::NoteUnavailable)
    }

    fn note_access(&self, member: &TeamMember, name: &str) -> Result<(), TeamError> {
        if self
            .database
            .team_note_member_ids(&member.worktree, name)?
            .contains(&member.id)
        {
            Ok(())
        } else {
            Err(TeamError::NoteUnavailable)
        }
    }

    pub fn note_names_for(
        &self,
        caller: &str,
        bot: Option<&str>,
        worktree: &str,
    ) -> Result<Vec<String>, TeamError> {
        let _turn = self.turn();
        let member = self.note_caller(caller, bot, worktree)?;
        Ok(self.database.member_note_names(&member.id)?)
    }

    pub fn read_note_for(
        &self,
        caller: &str,
        bot: Option<&str>,
        worktree: &str,
        name: &str,
    ) -> Result<String, TeamError> {
        let _turn = self.turn();
        let member = self.note_caller(caller, bot, worktree)?;
        self.note_access(&member, name)?;
        self.note(worktree, name)
    }

    /// A newly authored note starts linked to its author. Existing links never broaden:
    /// a node cannot overwrite a different node's note just by guessing its name.
    pub fn write_note_for(
        &self,
        caller: &str,
        bot: Option<&str>,
        worktree: &str,
        name: &str,
        content: &str,
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        let member = self.note_caller(caller, bot, worktree)?;
        let name = clean_note(name, content)?;
        if self.database.team_note(worktree, &name)?.is_some() {
            self.note_access(&member, &name)?;
            self.database.save_team_note(worktree, &name, content)?;
        } else {
            self.database
                .create_linked_note(worktree, &name, content, &member.id)?;
        }
        Ok(())
    }

    pub fn edit_note_for(
        &self,
        caller: &str,
        bot: Option<&str>,
        worktree: &str,
        name: &str,
        old: &str,
        new: &str,
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        let member = self.note_caller(caller, bot, worktree)?;
        self.note_access(&member, name)?;
        self.edit_note_locked(worktree, name, old, new)
    }

    /// Creates a note, or replaces its text.
    #[cfg(any(test, feature = "test-support"))]
    pub fn write_note(&self, worktree: &str, name: &str, content: &str) -> Result<(), TeamError> {
        let _turn = self.turn();
        let name = clean_note(name, content)?;
        Ok(self.database.save_team_note(worktree, &name, content)?)
    }

    /// Creates a note, or replaces its text when the note still reads `expected`: a new note needs `None`, and
    /// an existing one must read exactly what the screen had. Returns false and writes nothing when it moved on,
    /// so an edit made meanwhile is never overwritten.
    pub fn save_note_if(
        &self,
        worktree: &str,
        name: &str,
        expected: Option<&str>,
        content: &str,
    ) -> Result<bool, TeamError> {
        let _turn = self.turn();
        let name = clean_note(name, content)?;
        if self.database.team_note(worktree, &name)?.as_deref() != expected {
            return Ok(false);
        }
        self.database.save_team_note(worktree, &name, content)?;
        Ok(true)
    }

    /// Replaces `old` by `new` in a note, when `old` appears exactly once.
    #[cfg(any(test, feature = "test-support"))]
    pub fn edit_note(
        &self,
        worktree: &str,
        name: &str,
        old: &str,
        new: &str,
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        self.edit_note_locked(worktree, name, old, new)
    }

    fn edit_note_locked(
        &self,
        worktree: &str,
        name: &str,
        old: &str,
        new: &str,
    ) -> Result<(), TeamError> {
        let content = self.note(worktree, name)?;
        if old.is_empty() || content.matches(old).count() != 1 {
            return Err(TeamError::EditNotUnique);
        }
        let content = content.replacen(old, new, 1);
        let name = clean_note(name, &content)?;
        Ok(self.database.save_team_note(worktree, &name, &content)?)
    }

    pub fn delete_note(&self, worktree: &str, name: &str) -> Result<(), TeamError> {
        let _turn = self.turn();
        if self.database.delete_team_note(worktree, name)? {
            Ok(())
        } else {
            Err(TeamError::NoNote(name.to_owned()))
        }
    }

    /// Links a note of the worktree's team to one of its members for on-demand reads. A link changes
    /// no task and starts nothing. A member of another worktree is refused.
    pub fn link_note(&self, worktree: &str, name: &str, member_id: &str) -> Result<(), TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        if member_of(&members, member_id)?.worktree != worktree {
            return Err(TeamError::OtherWorktree);
        }
        if self.database.team_note(worktree, name)?.is_none() {
            return Err(TeamError::NoNote(name.to_owned()));
        }
        Ok(self.database.link_team_note(worktree, name, member_id)?)
    }

    /// Takes the link between a note and a member away. Removing a link that is not there changes nothing.
    pub fn unlink_note(
        &self,
        worktree: &str,
        name: &str,
        member_id: &str,
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        self.database.unlink_team_note(worktree, name, member_id)?;
        Ok(())
    }

    /// The ids of the members a note is linked to.
    #[cfg(any(test, feature = "test-support"))]
    pub fn linked_members(&self, worktree: &str, name: &str) -> Result<Vec<String>, TeamError> {
        Ok(self.database.team_note_member_ids(worktree, name)?)
    }

    /// The names of the notes linked to a member.
    #[cfg(any(test, feature = "test-support"))]
    pub fn linked_notes(&self, member_id: &str) -> Result<Vec<String>, TeamError> {
        Ok(self.database.member_note_names(member_id)?)
    }

    /// Attaches a terminal session to an agent, or detaches it with None. The worktree stays, so a session
    /// restored later goes back there.
    pub fn set_session(&self, member_id: &str, session_id: Option<&str>) -> Result<(), TeamError> {
        self.set_session_for_worktree(member_id, session_id, None)
    }

    pub fn set_session_for_worktree(
        &self,
        member_id: &str,
        session_id: Option<&str>,
        worktree: Option<&str>,
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        let mut member = member_of(&members, member_id)?.clone();
        if worktree.is_some_and(|worktree| worktree != member.worktree) {
            return Err(TeamError::OtherWorktree);
        }
        check_agent_only(&member)?;
        let session_id = session_id.map(clean_session_id).transpose()?;
        if let Some(session_id) = &session_id {
            check_session_free(&members, session_id, Some(member_id))?;
        }
        member.session_id = session_id;
        self.database
            .team_transaction(|connection| update_session(connection, &member))?;
        Ok(())
    }

    /// Records that a member's worker started: its agent, its session and the worktree it works in. The
    /// session reports its messages to `notify_session`. The member keeps its place in the tree.
    pub fn start_worker(
        &self,
        member_id: &str,
        harness: HarnessId,
        session_id: &str,
        execution_worktree: &str,
        notify_session: &str,
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        let member = member_of(&members, member_id)?;
        check_agent_only(member)?;
        let session_id = clean_session_id(session_id)?;
        check_session_free(&members, &session_id, Some(member_id))?;
        self.database.team_transaction(|connection| {
            start_worker_row(
                connection,
                member_id,
                harness_name(harness),
                &session_id,
                execution_worktree,
                notify_session,
            )
        })?;
        Ok(())
    }

    /// Sets where a member's task stands.
    pub fn set_task_state(&self, member_id: &str, state: TaskState) -> Result<(), TeamError> {
        let _turn = self.turn();
        self.database
            .team_transaction(|connection| set_task_state_row(connection, member_id, state))?;
        Ok(())
    }

    /// Sets whether a member's worker is still in charge of its task.
    pub fn set_dispatch_state(
        &self,
        member_id: &str,
        state: DispatchState,
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        self.database
            .team_transaction(|connection| set_dispatch_state_row(connection, member_id, state))?;
        Ok(())
    }

    /// Writes a worker's report: its task ends in `state`, and the message is kept for its orchestrator.
    pub fn record_report(
        &self,
        member_id: &str,
        state: TaskState,
        message: &TeamMessage,
    ) -> Result<(), TeamError> {
        let _turn = self.turn();
        self.database.team_transaction(|connection| {
            set_task_state_row(connection, member_id, state)?;
            insert_message(connection, message)
        })?;
        Ok(())
    }

    /// Keeps a message for a member's orchestrator.
    pub fn add_message(&self, message: &TeamMessage) -> Result<(), TeamError> {
        let _turn = self.turn();
        self.database
            .team_transaction(|connection| insert_message(connection, message))?;
        Ok(())
    }

    /// The messages nobody has read from the members under any of `parent_ids`, which are then marked read.
    pub fn take_unread_messages(
        &self,
        parent_ids: &[String],
    ) -> Result<Vec<TeamMessage>, TeamError> {
        let _turn = self.turn();
        Ok(self
            .database
            .team_transaction(|connection| take_unread_messages(connection, parent_ids))?)
    }

    /// An old unread report remains deliverable without allowing release of a newer attempt.
    pub fn is_current_report(&self, id: &str) -> Result<bool, TeamError> {
        let _turn = self.turn();
        Ok(team_work::is_current_report(&self.database.lock(), id)?)
    }

    /// The reports nobody has read from the workers that `notify_session` started, which are then marked read.
    pub fn take_unread_reports(&self, notify_session: &str) -> Result<Vec<TeamMessage>, TeamError> {
        let _turn = self.turn();
        Ok(self
            .database
            .team_transaction(|connection| take_unread_reports(connection, notify_session))?)
    }

    /// The members whose worker `notify_session` started, each with its newest report kind, read under the turn.
    /// Nothing is marked read: this is only what the thread shows.
    pub fn started_by(
        &self,
        notify_session: &str,
    ) -> Result<Vec<(TeamMember, Option<MessageKind>)>, TeamError> {
        let _turn = self.turn();
        let rows = self
            .database
            .team_transaction(|connection| reports_started_by(connection, notify_session))?;
        let members = self.database.team_members()?;
        Ok(rows
            .into_iter()
            .filter_map(|(id, kind)| {
                members
                    .iter()
                    .find(|member| member.id == id)
                    .map(|member| (member.clone(), kind))
            })
            .collect())
    }

    /// Records a question as waiting for its answer, before it is typed into its target.
    pub fn open_query(&self, query: &TeamQuery) -> Result<(), TeamError> {
        let _turn = self.turn();
        self.database
            .team_transaction(|connection| insert_query(connection, query))?;
        Ok(())
    }

    /// Answers a question that waits. False, and nothing written, when it was already answered or ended: an answer
    /// never replaces an earlier one.
    pub fn answer_query(&self, id: &str, answer: &str, at: i64) -> Result<bool, TeamError> {
        let _turn = self.turn();
        Ok(self
            .database
            .team_transaction(|connection| answer_query_row(connection, id, answer, at))?)
    }

    /// Ends a question that waits without an answer. False when it was not waiting.
    pub fn end_query(&self, id: &str) -> Result<bool, TeamError> {
        let _turn = self.turn();
        Ok(self
            .database
            .team_transaction(|connection| end_query_row(connection, id))?)
    }

    pub fn mark_report_asked(&self, id: &str) -> Result<(), TeamError> {
        let _turn = self.turn();
        self.database
            .team_transaction(|connection| mark_report_asked_row(connection, id))?;
        Ok(())
    }

    pub fn query(&self, id: &str) -> Result<Option<TeamQuery>, TeamError> {
        Ok(self
            .database
            .team_transaction(|connection| query_row(connection, id))?)
    }

    /// The questions to a member that still wait for an answer, oldest first.
    pub fn waiting_queries_of(&self, target_id: &str) -> Result<Vec<TeamQuery>, TeamError> {
        Ok(self
            .database
            .team_transaction(|connection| waiting_queries_of(connection, target_id))?)
    }

    /// Every question of a worktree's team, with its state.
    pub fn queries_of_worktree(&self, worktree: &str) -> Result<Vec<TeamQuery>, TeamError> {
        Ok(self
            .database
            .team_transaction(|connection| queries_of_worktree(connection, worktree))?)
    }

    /// Keeps the changes of the turn that ended with a message. A row that cannot be written is an error the caller
    /// may ignore: the message stands either way.
    pub fn record_turn_changes(
        &self,
        message_id: &str,
        changes: &TurnChanges,
    ) -> Result<(), TeamError> {
        let text = serde_json::to_string(changes).unwrap_or_default();
        self.database
            .team_transaction(|connection| insert_turn_changes(connection, message_id, &text))?;
        Ok(())
    }

    /// The changes of the turn that ended with a message, when one was kept.
    pub fn turn_changes_of(&self, message_id: &str) -> Result<Option<TurnChanges>, TeamError> {
        let text = self
            .database
            .team_transaction(|connection| turn_changes_text(connection, message_id))?;
        Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
    }

    /// Marks messages unread again, for a hand-over that did not go through.
    pub fn mark_unread(&self, message_ids: &[String]) -> Result<(), TeamError> {
        let _turn = self.turn();
        self.database
            .team_transaction(|connection| mark_unread(connection, message_ids))?;
        Ok(())
    }

    /// The session a member's worker reports to, when it has started.
    pub fn notify_session_of(&self, member_id: &str) -> Result<Option<String>, TeamError> {
        let _turn = self.turn();
        Ok(self.database.notify_session_of(member_id)?)
    }

    /// The messages a member has had, oldest first. Reading them does not mark them read.
    pub fn messages_of(&self, member_id: &str) -> Result<Vec<TeamMessage>, TeamError> {
        let _turn = self.turn();
        Ok(self.database.messages_of(member_id)?)
    }

    /// Removes a member. Its lines and what it waits for go with it. The members it orchestrated answer to no
    /// one, and lose their task. Returns the terminal session the member ran in, so the screen can close it.
    pub fn dismiss_member(&self, member_id: &str) -> Result<Option<String>, TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        let session_id = member_of(&members, member_id)?.session_id.clone();
        self.database.team_transaction(|connection| {
            team_work::preserve_dismissed_work(connection, member_id)?;
            clear_tasks_of(connection, member_id)?;
            remove_member(connection, member_id)
        })?;
        Ok(session_id)
    }

    /// Dismisses the member that holds a terminal session, if one does. Returns whether one did.
    pub fn dismiss_holder(&self, session_id: &str) -> Result<bool, TeamError> {
        let holder = self
            .members()?
            .into_iter()
            .find(|member| member.session_id.as_deref() == Some(session_id));
        let Some(holder) = holder else {
            return Ok(false);
        };
        match self.dismiss_member(&holder.id) {
            Ok(_) => Ok(true),
            // Dismissed by another change since it was read: nothing left to do.
            Err(TeamError::MemberNotFound(_)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// The members `remove_bot` would take, without taking them: the bot's and every member under them.
    pub fn bot_members(&self, bot_id: &str) -> Result<Vec<TeamMember>, TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        let gone = bot_and_its_members(&members, bot_id);
        Ok(members
            .into_iter()
            .filter(|member| gone.contains(&member.id))
            .collect())
    }

    /// Removes a bot and all its descendants from every worktree's team. Returns the removed members from
    /// the same snapshot, so their sessions can be closed without touching anyone outside the removed subtree.
    pub fn remove_bot(&self, bot_id: &str) -> Result<Vec<TeamMember>, TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        let gone = bot_and_its_members(&members, bot_id);
        self.remove_members(&gone)?;
        Ok(members
            .into_iter()
            .filter(|member| gone.contains(&member.id))
            .collect())
    }

    /// Removes a bot's team subtree from one project's main worktree, leaving its other projects alone.
    pub fn remove_bot_from_worktree(
        &self,
        bot_id: &str,
        worktree: &str,
    ) -> Result<Vec<TeamMember>, TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        let subtree = bot_and_its_members(&members, bot_id);
        let gone: Vec<String> = members
            .iter()
            .filter(|member| member.worktree == worktree && subtree.contains(&member.id))
            .map(|member| member.id.clone())
            .collect();
        self.remove_members(&gone)?;
        Ok(members
            .into_iter()
            .filter(|member| gone.contains(&member.id))
            .collect())
    }

    /// Removes every bot that `bot_exists` no longer accepts, each with the same cascade as `remove_bot`, in one
    /// transaction. The app calls it once at startup, to clear a bot deleted before its team lines went with it.
    /// Returns how many members went.
    pub fn remove_missing_bots(
        &self,
        bot_exists: impl Fn(&str) -> bool,
    ) -> Result<usize, TeamError> {
        let _turn = self.turn();
        let members = self.database.team_members()?;
        let mut gone: Vec<String> = members
            .iter()
            .filter_map(|member| member.bot_id.as_deref())
            .filter(|bot_id| !bot_exists(bot_id))
            .flat_map(|bot_id| bot_and_its_members(&members, bot_id))
            .collect();
        gone.sort_unstable();
        gone.dedup();
        self.remove_members(&gone)
    }

    /// Removes the members in one transaction, and returns how many were listed.
    fn remove_members(&self, gone: &[String]) -> Result<usize, TeamError> {
        self.database.team_transaction(|connection| {
            for id in gone {
                remove_member(connection, id)?;
            }
            Ok(())
        })?;
        Ok(gone.len())
    }

    /// Draws or removes the line between two members. Removing a line is always allowed.
    pub fn set_linked(&self, a: &str, b: &str, linked: bool) -> Result<(), TeamError> {
        let _turn = self.turn();
        let pair = TeamPair::between(a, b);
        if linked {
            let members = self.database.team_members()?;
            let pairs = self.database.team_pairs()?;
            check_pair(&members, &pairs, a, b)?;
            self.database
                .team_transaction(|connection| insert_pair(connection, &pair))?;
        } else {
            self.database
                .team_transaction(|connection| remove_pair(connection, &pair))?;
        }
        Ok(())
    }
}

/// The lines of what members wait for, except the ones `member_id` itself has. Those are the ones a change replaces.
fn other_edges(members: &[TeamMember], member_id: &str) -> Vec<(String, String)> {
    members
        .iter()
        .filter(|member| member.id != member_id)
        .flat_map(|member| {
            member
                .depends_on
                .iter()
                .map(|dependency| (member.id.clone(), dependency.clone()))
        })
        .collect()
}

/// A new member under no one, with no task and not an orchestrator. The caller sets the rest.
fn blank_member(worktree: String, kind: TeamMemberKind, role: String) -> TeamMember {
    TeamMember {
        id: new_id(),
        worktree,
        kind,
        role,
        harness: None,
        bot_id: None,
        parent_id: None,
        orchestrator: false,
        task: String::new(),
        acceptance: String::new(),
        task_state: None,
        depends_on: Vec::new(),
        dispatch_state: None,
        execution_worktree: None,
        session_id: None,
        expanded: false,
        worker_state: None,
        last_message: None,
        start_when_released: false,
    }
}

/// The bot's members in every worktree, then every member under them at any depth. Each id is listed once, so a
/// loop in the stored parents still ends.
fn bot_and_its_members(members: &[TeamMember], bot_id: &str) -> Vec<String> {
    let mut found: Vec<String> = members
        .iter()
        .filter(|member| {
            member.kind == TeamMemberKind::Bot && member.bot_id.as_deref() == Some(bot_id)
        })
        .map(|member| member.id.clone())
        .collect();
    let mut next = 0;
    while let Some(parent) = found.get(next).cloned() {
        next += 1;
        for member in members {
            if member.parent_id.as_deref() == Some(parent.as_str()) && !found.contains(&member.id) {
                found.push(member.id.clone());
            }
        }
    }
    found
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
