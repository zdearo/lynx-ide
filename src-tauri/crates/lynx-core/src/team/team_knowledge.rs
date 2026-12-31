//! What a team keeps besides its members: role presets (a name and the prompt of that role, for every team),
//! the notes each team shares, by worktree, and which of its members each note is linked to.

use rusqlite::{OptionalExtension, params};

use crate::database::{Database, DatabaseError};

use super::team_model::{TeamNote, TeamNoteLink};

impl Database {
    pub fn approved_role(&self, member: &str) -> Result<Option<(String, String)>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT role_id, revision FROM team_role_profiles WHERE member_id = ?1",
                [member],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    pub fn save_role_selection(
        &self,
        member: &str,
        selection: Option<(&str, &str)>,
    ) -> Result<(), DatabaseError> {
        let connection = self.lock();
        if let Some((id, revision)) = selection {
            connection.execute(
                "INSERT INTO team_role_profiles (member_id, role_id, revision) VALUES (?1, ?2, ?3)
                 ON CONFLICT (member_id) DO UPDATE SET role_id = excluded.role_id, revision = excluded.revision",
                params![member, id, revision],
            )?;
        } else {
            connection.execute(
                "DELETE FROM team_role_profiles WHERE member_id = ?1",
                [member],
            )?;
        }
        Ok(())
    }

    /// Every role preset as (name, prompt), by name.
    pub fn team_roles(&self) -> Result<Vec<(String, String)>, DatabaseError> {
        let connection = self.lock();
        let mut statement =
            connection.prepare("SELECT name, prompt FROM team_roles ORDER BY name")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The prompt of the preset called `name`, ignoring case.
    pub fn team_role_prompt(&self, name: &str) -> Result<Option<String>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT prompt FROM team_roles WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Creates the preset, or replaces the prompt of the one with that name.
    pub fn save_team_role(&self, name: &str, prompt: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT INTO team_roles (name, prompt) VALUES (?1, ?2)
             ON CONFLICT (name) DO UPDATE SET prompt = excluded.prompt",
            params![name, prompt],
        )?;
        Ok(())
    }

    /// Removes the preset. Returns whether there was one.
    pub fn delete_team_role(&self, name: &str) -> Result<bool, DatabaseError> {
        Ok(self
            .lock()
            .execute("DELETE FROM team_roles WHERE name = ?1", [name])?
            > 0)
    }

    /// Every note of every worktree's team, in worktree and name order.
    pub fn team_notes(&self) -> Result<Vec<TeamNote>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection
            .prepare("SELECT worktree, name, content FROM team_notes ORDER BY worktree, name")?;
        let rows = statement.query_map([], |row| {
            Ok(TeamNote {
                worktree: row.get(0)?,
                name: row.get(1)?,
                body: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The names of the notes a worktree's team shares, by name.
    #[cfg(any(test, feature = "test-support"))]
    pub fn team_note_names(&self, worktree: &str) -> Result<Vec<String>, DatabaseError> {
        let connection = self.lock();
        let mut statement =
            connection.prepare("SELECT name FROM team_notes WHERE worktree = ?1 ORDER BY name")?;
        let rows = statement.query_map([worktree], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn team_note(&self, worktree: &str, name: &str) -> Result<Option<String>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT content FROM team_notes WHERE worktree = ?1 AND name = ?2",
                params![worktree, name],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Creates the note, or replaces its content.
    pub fn save_team_note(
        &self,
        worktree: &str,
        name: &str,
        content: &str,
    ) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT INTO team_notes (worktree, name, content) VALUES (?1, ?2, ?3)
             ON CONFLICT (worktree, name) DO UPDATE SET content = excluded.content",
            params![worktree, name, content],
        )?;
        Ok(())
    }

    pub fn create_linked_note(
        &self,
        worktree: &str,
        name: &str,
        content: &str,
        member_id: &str,
    ) -> Result<(), DatabaseError> {
        self.team_transaction(|tx| {
            tx.execute(
                "INSERT INTO team_notes (worktree, name, content) VALUES (?1, ?2, ?3)",
                params![worktree, name, content],
            )?;
            tx.execute(
                "INSERT INTO team_note_members (worktree, note, member_id) VALUES (?1, ?2, ?3)",
                params![worktree, name, member_id],
            )?;
            Ok(())
        })
    }

    /// Removes the note and its links. Returns whether there was one.
    pub fn delete_team_note(&self, worktree: &str, name: &str) -> Result<bool, DatabaseError> {
        Ok(self.lock().execute(
            "DELETE FROM team_notes WHERE worktree = ?1 AND name = ?2",
            params![worktree, name],
        )? > 0)
    }

    /// Links a note to a member of its worktree's team. A link that is there already changes nothing.
    pub fn link_team_note(
        &self,
        worktree: &str,
        name: &str,
        member_id: &str,
    ) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT INTO team_note_members (worktree, note, member_id) VALUES (?1, ?2, ?3)
             ON CONFLICT (worktree, note, member_id) DO NOTHING",
            params![worktree, name, member_id],
        )?;
        Ok(())
    }

    /// Takes the link away. Returns whether there was one.
    pub fn unlink_team_note(
        &self,
        worktree: &str,
        name: &str,
        member_id: &str,
    ) -> Result<bool, DatabaseError> {
        Ok(self.lock().execute(
            "DELETE FROM team_note_members WHERE worktree = ?1 AND note = ?2 AND member_id = ?3",
            params![worktree, name, member_id],
        )? > 0)
    }

    /// Every link between a note and a member, in every worktree, in the order the snapshot lists them.
    pub fn team_note_links(&self) -> Result<Vec<TeamNoteLink>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT worktree, note, member_id FROM team_note_members ORDER BY worktree, note, member_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(TeamNoteLink {
                worktree: row.get(0)?,
                note: row.get(1)?,
                member_id: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The ids of the members a note is linked to, by id.
    pub fn team_note_member_ids(
        &self,
        worktree: &str,
        name: &str,
    ) -> Result<Vec<String>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT member_id FROM team_note_members WHERE worktree = ?1 AND note = ?2 ORDER BY member_id",
        )?;
        let rows = statement.query_map(params![worktree, name], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The names of the notes linked to a member, by name.
    pub fn member_note_names(&self, member_id: &str) -> Result<Vec<String>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection
            .prepare("SELECT note FROM team_note_members WHERE member_id = ?1 ORDER BY note")?;
        let rows = statement.query_map([member_id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}
