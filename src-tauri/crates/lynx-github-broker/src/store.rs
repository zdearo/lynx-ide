//! Broker-only durable credentials. Bearers and OAuth state are stored as hashes.
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use lynx_github::broker_client::{LinkedAccount, Login, RepoSelection};
use lynx_github::catalog_github::{GitHubCredentials, GitHubIdentity};
use ring::{digest, rand};
use rusqlite::{Connection, OptionalExtension, params};

use crate::{Failure, Result};

const FLOW_SECS: i64 = 600;
const SESSION_SECS: i64 = 90 * 24 * 60 * 60;

pub struct Store(Mutex<Connection>);

#[derive(Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: Vec<u8>,
    pub verifier: String,
}

pub struct Access {
    pub id: i64,
    pub token: String,
    pub refresh: String,
    pub expires: i64,
    pub refresh_expires: i64,
}

pub struct Scope {
    pub access: Access,
    pub repository: RepoSelection,
}

pub fn secret() -> Result<String> {
    let bytes =
        rand::generate::<[u8; 32]>(&rand::SystemRandom::new()).map_err(|_| Failure::Server)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes.expose()))
}

fn hash(value: &str) -> Vec<u8> {
    digest::digest(&digest::SHA256, value.as_bytes())
        .as_ref()
        .into()
}

pub fn challenge(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(hash(value))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;
            CREATE TABLE IF NOT EXISTS flows (
                id BLOB PRIMARY KEY, proof BLOB NOT NULL, state BLOB UNIQUE,
                verifier TEXT NOT NULL, expires INTEGER NOT NULL, code BLOB,
                user_id INTEGER, login TEXT, access TEXT, refresh TEXT,
                access_until INTEGER, refresh_until INTEGER
            );
            CREATE TABLE IF NOT EXISTS accounts (
                id INTEGER PRIMARY KEY, bearer BLOB NOT NULL UNIQUE, user_id INTEGER NOT NULL,
                access TEXT NOT NULL, refresh TEXT NOT NULL, access_until INTEGER NOT NULL,
                refresh_until INTEGER NOT NULL, session_until INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS scopes (
                id INTEGER PRIMARY KEY, bearer BLOB NOT NULL UNIQUE,
                account INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                installation INTEGER NOT NULL, repository INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS publications (
                installation INTEGER NOT NULL, repository INTEGER NOT NULL,
                number INTEGER NOT NULL, revision TEXT NOT NULL, at INTEGER NOT NULL,
                PRIMARY KEY(installation, repository, number, revision)
            );",
        )?;
        Ok(Self(Mutex::new(db)))
    }

    fn db(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.0.lock().map_err(|_| Failure::Server)
    }

    pub fn cleanup(&self) -> Result<()> {
        let db = self.db()?;
        db.execute("DELETE FROM flows WHERE expires <= ?1", [now()])?;
        db.execute(
            "DELETE FROM accounts WHERE session_until <= ?1 OR refresh_until <= ?1",
            [now()],
        )?;
        db.execute(
            "DELETE FROM publications WHERE at <= ?1",
            [now() - SESSION_SECS],
        )?;
        Ok(())
    }

    pub fn begin(&self, auth_url: impl FnOnce(&str, &str) -> String) -> Result<Login> {
        let attempt_id = secret()?;
        let proof = secret()?;
        let state = secret()?;
        let verifier = secret()?;
        let authorization_url = auth_url(&state, &challenge(&verifier));
        let n = self.db()?.execute(
            "INSERT INTO flows(id,proof,state,verifier,expires)
             SELECT ?1,?2,?3,?4,?5 WHERE (SELECT count(*) FROM flows WHERE expires>?6)<512",
            params![
                hash(&attempt_id),
                hash(&proof),
                hash(&state),
                verifier,
                now() + FLOW_SECS,
                now()
            ],
        )?;
        if n != 1 {
            return Err(Failure::Busy);
        }
        Ok(Login {
            attempt_id,
            proof,
            authorization_url,
        })
    }

    pub fn callback(&self, state: &str) -> Result<Attempt> {
        let db = self.db()?;
        let state = hash(state);
        let (id, verifier): (Vec<u8>, String) = db
            .query_row(
                "SELECT id,verifier FROM flows WHERE state=?1 AND expires>?2",
                params![state, now()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(Failure::Session)?;
        // Consume OAuth state and verifier before contacting the provider.
        db.execute("UPDATE flows SET state=NULL,verifier='' WHERE id=?1", [&id])?;
        Ok(Attempt { id, verifier })
    }

    pub fn ready(
        &self,
        attempt: &Attempt,
        actor: GitHubIdentity,
        keys: GitHubCredentials,
    ) -> Result<String> {
        let code = secret()?;
        let expiry = expires(&keys)?;
        let changed = self.db()?.execute(
            "UPDATE flows SET code=?2,user_id=?3,login=?4,access=?5,refresh=?6,access_until=?7,
             refresh_until=?8 WHERE id=?1 AND expires>?9",
            params![
                attempt.id,
                hash(&code),
                sql_id(actor.id)?,
                actor.login,
                keys.access_token,
                keys.refresh_token,
                expiry.0,
                expiry.1,
                now()
            ],
        )?;
        if changed != 1 {
            return Err(Failure::Session);
        }
        Ok(code)
    }

    pub fn finish(&self, id: &str, proof: &str, code: &str) -> Result<LinkedAccount> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        let id = hash(id);
        let proof = hash(proof);
        let code = hash(code);
        let identity = tx.query_row(
            "SELECT user_id,login FROM flows WHERE id=?1 AND proof=?2 AND code=?3 AND expires>?4",
            params![id, proof, code, now()],
            |row| Ok(GitHubIdentity { id: row.get::<_, i64>(0)? as u64, login: row.get(1)? }),
        ).optional()?.ok_or(Failure::Session)?;
        let token = secret()?;
        tx.execute(
            "INSERT INTO accounts(bearer,user_id,access,refresh,access_until,refresh_until,session_until)
             SELECT ?2,user_id,access,refresh,access_until,refresh_until,?3 FROM flows WHERE id=?1",
            params![id, hash(&token), now() + SESSION_SECS],
        )?;
        tx.execute("DELETE FROM flows WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(LinkedAccount { identity, token })
    }

    pub fn account(&self, bearer: &str) -> Result<Access> {
        self.db()?
            .query_row(
                "SELECT id,access,refresh,access_until,refresh_until FROM accounts
             WHERE bearer=?1 AND session_until>?2 AND refresh_until>?2",
                params![hash(bearer), now()],
                read_access,
            )
            .optional()?
            .ok_or(Failure::Session)
    }

    pub fn scope(&self, bearer: &str) -> Result<Scope> {
        self.db()?.query_row(
            "SELECT a.id,a.access,a.refresh,a.access_until,a.refresh_until,s.installation,s.repository
             FROM accounts a JOIN scopes s ON s.account=a.id
             WHERE s.bearer=?1 AND a.session_until>?2 AND a.refresh_until>?2",
            params![hash(bearer), now()],
            |row| Ok(Scope {
                access: read_access(row)?,
                repository: RepoSelection { installation_id: row.get::<_, i64>(5)? as u64, repository_id: row.get::<_, i64>(6)? as u64 },
            }),
        ).optional()?.ok_or(Failure::Session)
    }

    pub fn renewed(&self, id: i64, keys: GitHubCredentials) -> Result<Access> {
        let exp = expires(&keys)?;
        let refresh = keys.refresh_token.ok_or(Failure::Session)?;
        let n = self.db()?.execute(
            "UPDATE accounts SET access=?2,refresh=?3,access_until=?4,refresh_until=?5
             WHERE id=?1 AND session_until>?6",
            params![id, keys.access_token, refresh, exp.0, exp.1, now()],
        )?;
        if n != 1 {
            return Err(Failure::Session);
        }
        Ok(Access {
            id,
            token: keys.access_token,
            refresh,
            expires: exp.0,
            refresh_expires: exp.1,
        })
    }

    pub fn grant(&self, account: i64, repository: RepoSelection) -> Result<String> {
        let token = secret()?;
        let n = self.db()?.execute(
            "INSERT INTO scopes(bearer,account,installation,repository)
             SELECT ?1,id,?3,?4 FROM accounts WHERE id=?2 AND session_until>?5
             AND (SELECT count(*) FROM scopes WHERE account=?2)<64",
            params![
                hash(&token),
                account,
                sql_id(repository.installation_id)?,
                sql_id(repository.repository_id)?,
                now()
            ],
        )?;
        if n != 1 {
            return Err(Failure::Session);
        }
        Ok(token)
    }

    pub fn revoke(&self, bearer: &str) -> Result<()> {
        self.db()?
            .execute("DELETE FROM scopes WHERE bearer=?1", [hash(bearer)])?;
        Ok(())
    }

    pub fn disconnect(&self, bearer: &str) -> Result<()> {
        self.db()?
            .execute("DELETE FROM accounts WHERE bearer=?1", [hash(bearer)])?;
        Ok(())
    }

    pub fn reserve(&self, repo: RepoSelection, number: u64, head: &str) -> Result<bool> {
        Ok(self.db()?.execute(
            "INSERT OR IGNORE INTO publications(installation,repository,number,revision,at)
             VALUES(?1,?2,?3,?4,?5)",
            params![
                sql_id(repo.installation_id)?,
                sql_id(repo.repository_id)?,
                sql_id(number)?,
                head,
                now()
            ],
        )? == 1)
    }

    pub fn release(&self, repo: RepoSelection, number: u64, head: &str) -> Result<()> {
        self.db()?.execute(
            "DELETE FROM publications WHERE installation=?1 AND repository=?2 AND number=?3 AND revision=?4",
            params![sql_id(repo.installation_id)?, sql_id(repo.repository_id)?, sql_id(number)?, head],
        )?;
        Ok(())
    }
}

impl Access {
    pub fn needs_refresh(&self) -> bool {
        self.expires <= now() + 30
    }

    pub fn can_refresh(&self) -> bool {
        self.refresh_expires > now()
    }
}

fn read_access(row: &rusqlite::Row<'_>) -> rusqlite::Result<Access> {
    Ok(Access {
        id: row.get(0)?,
        token: row.get(1)?,
        refresh: row.get(2)?,
        expires: row.get(3)?,
        refresh_expires: row.get(4)?,
    })
}

fn expires(keys: &GitHubCredentials) -> Result<(i64, i64)> {
    let time = now();
    Ok((
        time + keys.expires_in_secs.ok_or(Failure::Session)?.min(24 * 3600) as i64,
        time + keys
            .refresh_expires_in_secs
            .ok_or(Failure::Session)?
            .min(365 * 24 * 3600) as i64,
    ))
}

fn sql_id(value: u64) -> Result<i64> {
    if !(1..(1u64 << 53)).contains(&value) {
        return Err(Failure::Request);
    }
    Ok(value as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCESS: &str = "ghu_fixture_access_not_a_real_token";
    const REFRESH: &str = "ghr_fixture_refresh_not_a_real_token";

    #[test]
    fn connection_requires_callback_proof_and_one_time_code_and_revocation_cascades() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("test.sqlite");
        let store = Store::open(&db).unwrap();
        let state = std::cell::RefCell::new(None);
        let login = store
            .begin(|s, c| {
                assert_eq!(c.len(), 43);
                *state.borrow_mut() = Some(s.to_owned());
                "https://github.com/login/oauth/authorize".into()
            })
            .unwrap();
        let state = state.into_inner().unwrap();
        let attempt = store.callback(&state).unwrap();
        assert_eq!(store.callback(&state), Err(Failure::Session));
        let code = store
            .ready(
                &attempt,
                GitHubIdentity {
                    id: 21,
                    login: "alice".into(),
                },
                GitHubCredentials {
                    access_token: ACCESS.into(),
                    refresh_token: Some(REFRESH.into()),
                    expires_in_secs: Some(3600),
                    refresh_expires_in_secs: Some(3600),
                },
            )
            .unwrap();
        assert!(matches!(
            store.finish(&login.attempt_id, &secret().unwrap(), &code),
            Err(Failure::Session)
        ));
        assert!(matches!(
            store.finish(&login.attempt_id, &login.proof, &secret().unwrap()),
            Err(Failure::Session)
        ));
        let linked = store
            .finish(&login.attempt_id, &login.proof, &code)
            .unwrap();
        assert!(matches!(
            store.finish(&login.attempt_id, &login.proof, &code),
            Err(Failure::Session)
        ));
        let wire = serde_json::to_string(&linked).unwrap();
        assert!(!wire.contains(ACCESS) && !wire.contains(REFRESH));
        drop(store);
        let store = Store::open(&db).unwrap();
        let account = store.account(&linked.token).unwrap();
        assert!(store.scope(&linked.token).is_err());
        assert_eq!(account.token, ACCESS);
        let scope = store
            .grant(
                account.id,
                RepoSelection {
                    installation_id: 10,
                    repository_id: 11,
                },
            )
            .unwrap();
        assert!(store.account(&scope).is_err());
        let scoped = store.scope(&scope).unwrap();
        assert_eq!(scoped.repository.installation_id, 10);
        assert_eq!(scoped.repository.repository_id, 11);
        assert!(store.reserve(scoped.repository, 12, "some-head").unwrap());
        assert!(!store.reserve(scoped.repository, 12, "some-head").unwrap());
        store.revoke(&scope).unwrap();
        assert!(store.scope(&scope).is_err());
        assert!(store.account(&linked.token).is_ok());
        let renewed_scope = store.grant(account.id, scoped.repository).unwrap();
        let renewed = store.scope(&renewed_scope).unwrap();
        assert!(!store.reserve(renewed.repository, 12, "some-head").unwrap());
        let next = store
            .grant(
                account.id,
                RepoSelection {
                    installation_id: 10,
                    repository_id: 12,
                },
            )
            .unwrap();
        store.disconnect(&linked.token).unwrap();
        assert!(store.scope(&next).is_err());
        assert!(store.account(&linked.token).is_err());
    }
}
