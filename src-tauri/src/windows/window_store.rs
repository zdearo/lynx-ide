use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::params;

use crate::persistence::{AppDatabase, DatabaseError};

use super::window_models::{WindowClaim, WindowClaimKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowRecord {
    pub label: String,
    pub number: u32,
    pub parent_label: Option<String>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

pub struct LoadedWindows {
    pub records: Vec<WindowRecord>,
    pub claims: Vec<(WindowClaim, String)>,
}

#[derive(Clone)]
pub struct WindowStore {
    database: Arc<AppDatabase>,
}

impl WindowStore {
    pub fn new(database: Arc<AppDatabase>) -> Self {
        Self { database }
    }

    pub fn ensure_main(&self) -> Result<(), DatabaseError> {
        let connection = self.database.lock();
        connection.execute(
            "INSERT INTO app_windows (label, number, parent_label, created_at)
             VALUES (?1, 1, NULL, ?2)
             ON CONFLICT(label) DO UPDATE SET number = 1, parent_label = NULL",
            params![super::window_labels::MAIN_WINDOW_LABEL, now_seconds()],
        )?;
        Ok(())
    }

    pub fn load(&self) -> Result<LoadedWindows, DatabaseError> {
        let connection = self.database.lock();
        let mut windows = connection.prepare(
            "SELECT label, number, parent_label, x, y, width, height
             FROM app_windows ORDER BY number, label",
        )?;
        let records = windows
            .query_map([], |row| {
                Ok(WindowRecord {
                    label: row.get(0)?,
                    number: to_u32(row.get::<_, i64>(1)?),
                    parent_label: row.get(2)?,
                    x: row
                        .get::<_, Option<i64>>(3)?
                        .and_then(|value| i32::try_from(value).ok()),
                    y: row
                        .get::<_, Option<i64>>(4)?
                        .and_then(|value| i32::try_from(value).ok()),
                    width: row
                        .get::<_, Option<i64>>(5)?
                        .and_then(|value| u32::try_from(value).ok()),
                    height: row
                        .get::<_, Option<i64>>(6)?
                        .and_then(|value| u32::try_from(value).ok()),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut claims =
            connection.prepare("SELECT kind, id, label FROM window_claims ORDER BY kind, id")?;
        let raw_claims = claims
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let parsed = raw_claims
            .into_iter()
            .filter_map(|(kind, id, label)| {
                let kind = WindowClaimKind::parse(&kind)?;
                Some((WindowClaim { kind, id }, label))
            })
            .collect();
        Ok(LoadedWindows {
            records,
            claims: parsed,
        })
    }

    pub fn create_window_pending(
        &self,
        record: &WindowRecord,
        claim: &WindowClaim,
    ) -> Result<(), DatabaseError> {
        let mut connection = self.database.lock();
        let transaction = connection.transaction()?;
        transaction.execute(
            "INSERT INTO app_windows (label, number, parent_label, x, y, width, height, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                record.label,
                i64::from(record.number),
                record.parent_label,
                record.x.map(i64::from),
                record.y.map(i64::from),
                record.width.map(i64::from),
                record.height.map(i64::from),
                now_seconds()
            ],
        )?;
        transaction.execute(
            "DELETE FROM window_claims WHERE kind = ?1 AND id = ?2",
            params![claim.kind.as_str(), claim.id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn set_claims_owner(
        &self,
        claims: &[WindowClaim],
        label: &str,
    ) -> Result<(), DatabaseError> {
        let mut connection = self.database.lock();
        let transaction = connection.transaction()?;
        for claim in claims {
            transaction.execute(
                "INSERT INTO window_claims (kind, id, label) VALUES (?1, ?2, ?3)
                 ON CONFLICT(kind, id) DO UPDATE SET label = excluded.label",
                params![claim.kind.as_str(), claim.id, label],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn set_claim_owner(&self, claim: &WindowClaim, label: &str) -> Result<(), DatabaseError> {
        let connection = self.database.lock();
        connection.execute(
            "INSERT INTO window_claims (kind, id, label) VALUES (?1, ?2, ?3)
             ON CONFLICT(kind, id) DO UPDATE SET label = excluded.label",
            params![claim.kind.as_str(), claim.id, label],
        )?;
        Ok(())
    }

    pub fn set_parent(&self, label: &str, parent: Option<&str>) -> Result<(), DatabaseError> {
        let connection = self.database.lock();
        connection.execute(
            "UPDATE app_windows SET parent_label = ?1 WHERE label = ?2",
            params![parent, label],
        )?;
        Ok(())
    }

    pub fn update_position(&self, label: &str, x: i32, y: i32) -> Result<(), DatabaseError> {
        let connection = self.database.lock();
        connection.execute(
            "UPDATE app_windows SET x = ?1, y = ?2 WHERE label = ?3",
            params![i64::from(x), i64::from(y), label],
        )?;
        Ok(())
    }

    pub fn update_size(&self, label: &str, width: u32, height: u32) -> Result<(), DatabaseError> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        let connection = self.database.lock();
        connection.execute(
            "UPDATE app_windows SET width = ?1, height = ?2 WHERE label = ?3",
            params![i64::from(width), i64::from(height), label],
        )?;
        Ok(())
    }

    /// Returns a window's claims to `return_target`, closes it and reparents its children.
    /// `moves` carries specific rollback destinations (pending transfers) applied first.
    pub fn close_window(
        &self,
        label: &str,
        return_target: &str,
        moves: &[(WindowClaim, String)],
    ) -> Result<(), DatabaseError> {
        let mut connection = self.database.lock();
        let transaction = connection.transaction()?;
        for (claim, target) in moves {
            transaction.execute(
                "UPDATE window_claims SET label = ?1 WHERE kind = ?2 AND id = ?3",
                params![target, claim.kind.as_str(), claim.id],
            )?;
        }
        transaction.execute(
            "UPDATE window_claims SET label = ?1 WHERE label = ?2",
            params![return_target, label],
        )?;
        transaction.execute(
            "UPDATE app_windows SET parent_label = ?1 WHERE parent_label = ?2",
            params![return_target, label],
        )?;
        transaction.execute("DELETE FROM app_windows WHERE label = ?1", params![label])?;
        transaction.commit()?;
        Ok(())
    }

    pub fn release_window_claims(
        &self,
        label: &str,
        return_target: &str,
        moves: &[(WindowClaim, String)],
    ) -> Result<(), DatabaseError> {
        let mut connection = self.database.lock();
        let transaction = connection.transaction()?;
        for (claim, target) in moves {
            transaction.execute(
                "UPDATE window_claims SET label = ?1 WHERE kind = ?2 AND id = ?3",
                params![target, claim.kind.as_str(), claim.id],
            )?;
        }
        transaction.execute(
            "UPDATE window_claims SET label = ?1 WHERE label = ?2",
            params![return_target, label],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn discard_claim(&self, claim: &WindowClaim) -> Result<(), DatabaseError> {
        let connection = self.database.lock();
        connection.execute(
            "DELETE FROM window_claims WHERE kind = ?1 AND id = ?2",
            params![claim.kind.as_str(), claim.id],
        )?;
        Ok(())
    }
}

fn to_u32(value: i64) -> u32 {
    u32::try_from(value).unwrap_or(0)
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}
