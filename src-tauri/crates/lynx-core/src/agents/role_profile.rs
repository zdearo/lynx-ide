//! Portable, explicitly opted-in Team roles. These files are not provider project rules.
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use specta::Type;

use super::startup_context::MAX_ROLE_BYTES;

const FOLDER: &str = ".lynx";
const ROLES: &str = "roles";
const ROLE_FILE: &str = "ROLE.md";

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RoleProfile {
    pub id: String,
    pub instructions: String,
    pub revision: String,
}

fn refused(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id.ends_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && !matches!(
            id,
            "con"
                | "prn"
                | "aux"
                | "nul"
                | "com1"
                | "com2"
                | "com3"
                | "com4"
                | "com5"
                | "com6"
                | "com7"
                | "com8"
                | "com9"
                | "lpt1"
                | "lpt2"
                | "lpt3"
                | "lpt4"
                | "lpt5"
                | "lpt6"
                | "lpt7"
                | "lpt8"
                | "lpt9"
        )
}

/// Treat aliases and links as errors, including otherwise in-worktree symlinks. A role must
/// come from the indicated folder, not a different file or the user's provider config.
fn directory(root: &Path, pieces: &[&str], create: bool) -> io::Result<PathBuf> {
    let root = fs::canonicalize(root)?;
    let mut path = root.clone();
    for piece in pieces {
        path.push(piece);
        if create {
            match fs::create_dir(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err),
            }
        }
        if !fs::symlink_metadata(&path)?.file_type().is_dir() || fs::canonicalize(&path)? != path {
            return Err(refused(
                "The Lynx role folder must be a regular folder inside this worktree.",
            ));
        }
    }
    Ok(path)
}

pub fn list(root: &Path) -> io::Result<Vec<String>> {
    let path = match directory(root, &[FOLDER, ROLES], false) {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut ids = Vec::new();
    for entry in fs::read_dir(path)?.take(1000) {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(id) = name.to_str()
            && valid_id(id)
            && entry.file_type()?.is_dir()
            && fs::symlink_metadata(entry.path().join(ROLE_FILE))
                .is_ok_and(|meta| meta.file_type().is_file())
        {
            ids.push(id.to_owned());
        }
    }
    ids.sort();
    Ok(ids)
}

/// Validate instructions and calculate their revision independently of the storage ID.
pub fn from_text(id: &str, instructions: String) -> io::Result<RoleProfile> {
    if instructions.trim().is_empty()
        || instructions.len() > MAX_ROLE_BYTES
        || instructions
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
    {
        return Err(refused(
            "Use 1 to 8,000 bytes of plain-text role instructions.",
        ));
    }
    let revision = format!("{:x}", Sha256::digest(instructions.as_bytes()));
    Ok(RoleProfile {
        id: id.to_owned(),
        instructions,
        revision,
    })
}

pub fn read(root: &Path, id: &str) -> io::Result<RoleProfile> {
    if !valid_id(id) {
        return Err(refused(
            "Use a role ID such as qa-review: lowercase letters, digits and hyphens.",
        ));
    }
    let dir = directory(root, &[FOLDER, ROLES, id], false)?;
    let path = dir.join(ROLE_FILE);
    if !fs::symlink_metadata(&path)?.file_type().is_file() {
        return Err(refused("A role needs a regular ROLE.md file."));
    }
    let mut text = String::new();
    fs::File::open(path)?
        .take(MAX_ROLE_BYTES as u64 + 1)
        .read_to_string(&mut text)?;
    from_text(id, text)
}

pub fn save(
    root: &Path,
    id: &str,
    instructions: String,
    expected: Option<&str>,
) -> io::Result<RoleProfile> {
    if !valid_id(id) {
        return Err(refused(
            "Use a role ID such as qa-review: lowercase letters, digits and hyphens.",
        ));
    }
    let profile = from_text(id, instructions)?;
    let dir = directory(root, &[FOLDER, ROLES, id], true)?;
    let path = dir.join(ROLE_FILE);
    let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
    temp.write_all(profile.instructions.as_bytes())?;
    temp.as_file_mut().sync_all()?;
    if directory(root, &[FOLDER, ROLES, id], false)? != dir {
        return Err(refused("The role folder changed while saving."));
    }
    if let Some(revision) = expected {
        if read(root, id)?.revision != revision {
            return Err(refused(
                "The role changed on disk. Reopen it before saving.",
            ));
        }
        temp.persist(path).map_err(|err| err.error)?;
    } else {
        temp.persist_noclobber(path).map_err(|err| err.error)?;
    }
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_profile_can_be_shared_and_never_replaces_project_rules() {
        let tree = tempfile::tempdir().unwrap();
        fs::write(tree.path().join("AGENTS.md"), "project rules").unwrap();
        fs::write(tree.path().join("CLAUDE.md"), "claude project rules").unwrap();
        let a = save(tree.path(), "qa-review", "Review only.".into(), None).unwrap();
        assert_eq!(list(tree.path()).unwrap(), ["qa-review"]);
        assert!(save(tree.path(), "qa-review", "Not this.".into(), None).is_err());
        let b = save(
            tree.path(),
            "qa-review",
            "Review and test.".into(),
            Some(&a.revision),
        )
        .unwrap();
        assert_ne!(a.revision, b.revision);
        assert!(save(tree.path(), "qa-review", "Bad.".into(), Some(&a.revision)).is_err());
        assert_eq!(read(tree.path(), "qa-review").unwrap().revision, b.revision);
        assert_eq!(
            fs::read_to_string(tree.path().join("AGENTS.md")).unwrap(),
            "project rules"
        );
        assert_eq!(
            fs::read_to_string(tree.path().join("CLAUDE.md")).unwrap(),
            "claude project rules"
        );
        for invalid in ["../etc", "two/slugs", "-a", "Aux", "lpt4"] {
            assert!(save(tree.path(), invalid, "x".into(), None).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn reading_and_writing_refuse_symlink_roles() {
        let tree = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join(ROLE_FILE), "outside").unwrap();
        fs::create_dir_all(tree.path().join(".lynx/roles")).unwrap();
        std::os::unix::fs::symlink(outside.path(), tree.path().join(".lynx/roles/worker")).unwrap();
        assert!(list(tree.path()).unwrap().is_empty());
        assert!(read(tree.path(), "worker").is_err());
        assert!(save(tree.path(), "worker", "inside".into(), None).is_err());
        assert_eq!(
            fs::read_to_string(outside.path().join(ROLE_FILE)).unwrap(),
            "outside"
        );
    }
}
