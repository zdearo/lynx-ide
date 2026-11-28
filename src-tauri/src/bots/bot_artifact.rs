//! A bot's Markdown artifacts, kept on disk with their history. Each artifact has numbered versions that are
//! never rewritten, comments on those versions, and at most one draft waiting for the person's answer.
//!
//! Every change names what it was based on: a publish names the version it adds to, a draft names the version
//! it revises, and accepting or discarding names the draft it acts on. A change based on something that is no
//! longer the latest is refused with the current state, so a stale screen never replaces newer work, and a
//! draft is never overwritten by another one silently.
//!
//! Layout: `bots/<id>/artifacts/<name>/versions/000001.md`, ..., `comments.json` and `draft.json`.

// shortcut: nothing calls this yet; the IPC commands will, so drop this allow then.
#![allow(dead_code)]

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::private_file;

const ARTIFACTS_DIR: &str = "artifacts";
const VERSIONS_DIR: &str = "versions";
const DRAFT_FILE: &str = "draft.json";
const COMMENTS_FILE: &str = "comments.json";
const ORIGIN_FILE: &str = "origin.json";
const VERSION_SUFFIX: &str = ".md";
const MAX_NAME: usize = 40;
/// The longest artifact, in bytes.
pub const MAX_TEXT: usize = 200_000;
/// The longest comment, in characters.
pub const MAX_COMMENT: usize = 2000;
/// The most comments one artifact keeps.
pub const MAX_COMMENTS: usize = 200;

/// Every write in this process goes through this lock, so a check and the write after it never interleave.
static WRITES: Mutex<()> = Mutex::new(());

#[derive(Debug, thiserror::Error)]
pub enum ArtifactError {
    #[error("an artifact name is 1 to 40 characters: lowercase letters, digits and hyphens")]
    InvalidName,
    #[error("an artifact is up to 200000 bytes")]
    TooLarge,
    #[error("a comment needs 1 to 2000 characters")]
    InvalidComment,
    #[error("the artifact has too many comments")]
    TooManyComments,
    /// The version the change was based on is not the latest any more. `current` is the latest now.
    #[error("the artifact changed since it was read")]
    Conflict { current: Option<u32> },
    #[error("there is no draft to act on")]
    NoDraft,
    /// The draft the person looked at is not the one waiting now. `current` is the waiting draft's id.
    #[error("the draft changed since it was read")]
    DraftChanged { current: Option<String> },
    #[error("a draft is already waiting for an answer")]
    DraftExists { id: String },
    #[error("there is no version {0}")]
    UnknownVersion(u32),
    #[error("the artifact has no version yet")]
    NoVersion,
    #[error("could not read or write the artifact: {0}")]
    Io(#[from] io::Error),
    #[error("the artifact's files cannot be read: {0}")]
    Json(#[from] serde_json::Error),
}

/// A revision waiting for the person's answer. `based_on` is the version it revises.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub id: String,
    pub based_on: Option<u32>,
    /// Unix seconds.
    pub at: u32,
    pub text: String,
    /// The comments the draft was written from.
    pub comments: Vec<String>,
}

/// A comment on one version. Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    pub version: u32,
    pub text: String,
    pub at: u32,
}

/// What a screen shows of an artifact, read at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub head: Option<u32>,
    /// The latest version's text, if there is one.
    pub text: Option<String>,
    pub comments: Vec<Comment>,
    pub draft: Option<Draft>,
}

/// The latest version number, or `None` for an artifact nobody has published yet.
pub fn head(bot_dir: &Path, artifact: &str) -> Result<Option<u32>, ArtifactError> {
    let _reading = lock();
    head_of(&dir(bot_dir, artifact)?)
}

/// The thread and message an artifact's first version was saved from. Its drafts are only written while that
/// thread is not confidential, so it is kept for the check; an artifact without one cannot be revised.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactOrigin {
    pub thread: String,
    pub message: String,
    pub at: u32,
}

/// Where the artifact came from, if it was saved from a reply.
pub fn origin(bot_dir: &Path, artifact: &str) -> Result<Option<ArtifactOrigin>, ArtifactError> {
    let _reading = lock();
    match fs::read_to_string(dir(bot_dir, artifact)?.join(ORIGIN_FILE)) {
        Ok(text) => Ok(Some(serde_json::from_str(&text)?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Records the origin of an artifact. Written after its first version, so the origin only ever names a
/// version that exists.
pub fn set_origin(
    bot_dir: &Path,
    artifact: &str,
    thread: &str,
    message: &str,
) -> Result<ArtifactOrigin, ArtifactError> {
    let _writing = lock();
    let origin = ArtifactOrigin {
        thread: thread.to_owned(),
        message: message.to_owned(),
        at: now(),
    };
    let text = serde_json::to_string_pretty(&origin)?;
    private_file::write(&dir(bot_dir, artifact)?.join(ORIGIN_FILE), text.as_bytes())?;
    Ok(origin)
}

/// The names of the bot's artifacts, sorted. An artifact folder with a name that is not valid is not one.
pub fn list(bot_dir: &Path) -> Result<Vec<String>, ArtifactError> {
    let entries = match fs::read_dir(bot_dir.join(ARTIFACTS_DIR)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut names: Vec<String> = Vec::new();
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if valid_name(&name) {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// The text of one published version.
pub fn read_version(bot_dir: &Path, artifact: &str, version: u32) -> Result<String, ArtifactError> {
    let path = version_path(&dir(bot_dir, artifact)?, version);
    fs::read_to_string(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => ArtifactError::UnknownVersion(version),
        _ => error.into(),
    })
}

/// Everything a screen needs, read under the lock so the parts agree with each other.
pub fn snapshot(bot_dir: &Path, artifact: &str) -> Result<Snapshot, ArtifactError> {
    let _reading = lock();
    let folder = dir(bot_dir, artifact)?;
    let head = head_of(&folder)?;
    let text = match head {
        Some(version) => Some(read_version_at(&folder, version)?),
        None => None,
    };
    Ok(Snapshot {
        head,
        text,
        comments: read_comments_at(&folder)?,
        draft: read_draft_at(&folder)?,
    })
}

/// Publishes `text` as the next version, if the latest one is still `expected` (`None` for a first version).
pub fn publish(
    bot_dir: &Path,
    artifact: &str,
    text: &str,
    expected: Option<u32>,
) -> Result<u32, ArtifactError> {
    check_text(text)?;
    let _writing = lock();
    claim_next(&dir(bot_dir, artifact)?, expected, text)
}

/// Puts a revision of `based_on` up for the person's answer. Refused while another draft waits, so one is
/// never overwritten, and refused when `based_on` is no longer the latest version.
pub fn propose_draft(
    bot_dir: &Path,
    artifact: &str,
    text: &str,
    based_on: Option<u32>,
    comments: Vec<String>,
) -> Result<Draft, ArtifactError> {
    check_text(text)?;
    let _writing = lock();
    let folder = dir(bot_dir, artifact)?;
    let current = head_of(&folder)?;
    if current != based_on {
        return Err(ArtifactError::Conflict { current });
    }
    if let Some(waiting) = read_draft_at(&folder)? {
        return Err(ArtifactError::DraftExists { id: waiting.id });
    }
    let draft = Draft {
        id: uuid::Uuid::new_v4().simple().to_string(),
        based_on,
        at: now(),
        text: text.to_owned(),
        comments,
    };
    write_draft_at(&folder, &draft)?;
    Ok(draft)
}

/// Publishes the draft `draft_id` as the next version on top of `expected`, and clears it. The draft must have
/// been written from `expected`; otherwise it stays where it is for the person to look at again.
pub fn accept_draft(
    bot_dir: &Path,
    artifact: &str,
    draft_id: &str,
    expected: Option<u32>,
) -> Result<u32, ArtifactError> {
    let _writing = lock();
    let folder = dir(bot_dir, artifact)?;
    let draft = waiting_draft(&folder, draft_id)?;
    if draft.based_on != expected {
        return Err(ArtifactError::Conflict {
            current: head_of(&folder)?,
        });
    }
    let version = claim_next(&folder, expected, &draft.text)?;
    discard_at(&folder)?;
    Ok(version)
}

/// Drops the draft `draft_id`. Dropping a draft that is already gone is not an error; a different draft is
/// not dropped, because the person did not look at it.
pub fn discard_draft(bot_dir: &Path, artifact: &str, draft_id: &str) -> Result<(), ArtifactError> {
    let _writing = lock();
    let folder = dir(bot_dir, artifact)?;
    match read_draft_at(&folder)? {
        None => Ok(()),
        Some(draft) if draft.id == draft_id => discard_at(&folder),
        Some(draft) => Err(ArtifactError::DraftChanged {
            current: Some(draft.id),
        }),
    }
}

/// Adds a comment to version `version`, which must exist.
pub fn add_comment(
    bot_dir: &Path,
    artifact: &str,
    version: u32,
    text: &str,
) -> Result<Comment, ArtifactError> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_COMMENT {
        return Err(ArtifactError::InvalidComment);
    }
    let _writing = lock();
    let folder = dir(bot_dir, artifact)?;
    if !version_path(&folder, version).is_file() {
        return Err(ArtifactError::UnknownVersion(version));
    }
    let mut comments = read_comments_at(&folder)?;
    if comments.len() >= MAX_COMMENTS {
        return Err(ArtifactError::TooManyComments);
    }
    let comment = Comment {
        id: uuid::Uuid::new_v4().simple().to_string(),
        version,
        text: text.to_owned(),
        at: now(),
    };
    comments.push(comment.clone());
    write_comments_at(&folder, &comments)?;
    Ok(comment)
}

fn lock() -> MutexGuard<'static, ()> {
    WRITES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn dir(bot_dir: &Path, artifact: &str) -> Result<PathBuf, ArtifactError> {
    if !valid_name(artifact) {
        return Err(ArtifactError::InvalidName);
    }
    Ok(bot_dir.join(ARTIFACTS_DIR).join(artifact))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn check_text(text: &str) -> Result<(), ArtifactError> {
    if text.len() > MAX_TEXT {
        return Err(ArtifactError::TooLarge);
    }
    Ok(())
}

fn now() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u32::try_from(elapsed.as_secs()).ok())
        .unwrap_or(0)
}

fn version_path(folder: &Path, version: u32) -> PathBuf {
    folder
        .join(VERSIONS_DIR)
        .join(format!("{version:06}{VERSION_SUFFIX}"))
}

fn read_version_at(folder: &Path, version: u32) -> Result<String, ArtifactError> {
    fs::read_to_string(version_path(folder, version)).map_err(|error| match error.kind() {
        ErrorKind::NotFound => ArtifactError::UnknownVersion(version),
        _ => error.into(),
    })
}

fn head_of(folder: &Path) -> Result<Option<u32>, ArtifactError> {
    let entries = match fs::read_dir(folder.join(VERSIONS_DIR)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut latest = None;
    for entry in entries {
        let name = entry?.file_name();
        let number = name
            .to_str()
            .and_then(|name| name.strip_suffix(VERSION_SUFFIX))
            .and_then(|number| number.parse::<u32>().ok());
        latest = latest.max(number);
    }
    Ok(latest)
}

fn read_draft_at(folder: &Path) -> Result<Option<Draft>, ArtifactError> {
    match fs::read_to_string(folder.join(DRAFT_FILE)) {
        Ok(text) => Ok(Some(serde_json::from_str(&text)?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn write_draft_at(folder: &Path, draft: &Draft) -> Result<(), ArtifactError> {
    let text = serde_json::to_string_pretty(draft)?;
    private_file::write(&folder.join(DRAFT_FILE), text.as_bytes())?;
    Ok(())
}

fn discard_at(folder: &Path) -> Result<(), ArtifactError> {
    match fs::remove_file(folder.join(DRAFT_FILE)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn waiting_draft(folder: &Path, draft_id: &str) -> Result<Draft, ArtifactError> {
    let draft = read_draft_at(folder)?.ok_or(ArtifactError::NoDraft)?;
    if draft.id != draft_id {
        return Err(ArtifactError::DraftChanged {
            current: Some(draft.id),
        });
    }
    Ok(draft)
}

fn read_comments_at(folder: &Path) -> Result<Vec<Comment>, ArtifactError> {
    match fs::read_to_string(folder.join(COMMENTS_FILE)) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

fn write_comments_at(folder: &Path, comments: &[Comment]) -> Result<(), ArtifactError> {
    let text = serde_json::to_string_pretty(comments)?;
    private_file::write(&folder.join(COMMENTS_FILE), text.as_bytes())?;
    Ok(())
}

/// Writes `text` as the version after the head, which must be `expected`. The text is staged under a name the
/// head ignores, then hard-linked into place: the link fails when the version exists, so a version never
/// appears half-written and is never replaced.
fn claim_next(folder: &Path, expected: Option<u32>, text: &str) -> Result<u32, ArtifactError> {
    let current = head_of(folder)?;
    if current != expected {
        return Err(ArtifactError::Conflict { current });
    }
    let next = current.unwrap_or(0) + 1;
    let versions = folder.join(VERSIONS_DIR);
    fs::create_dir_all(&versions)?;
    let staged = versions.join(format!(".{next:06}.tmp"));
    private_file::write(&staged, text.as_bytes())?;
    let linked = fs::hard_link(&staged, version_path(folder, next));
    let _ = fs::remove_file(&staged);
    match linked {
        Ok(()) => Ok(next),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Err(ArtifactError::Conflict {
            current: head_of(folder)?,
        }),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn bot() -> TempDir {
        TempDir::new().expect("a temporary folder")
    }

    #[test]
    fn publishes_number_versions_in_order_and_leaves_no_staging_file() {
        let dir = bot();
        assert_eq!(head(dir.path(), "relatorio").expect("head"), None);

        assert_eq!(
            publish(dir.path(), "relatorio", "primeira", None).expect("first"),
            1
        );
        assert_eq!(
            publish(dir.path(), "relatorio", "segunda", Some(1)).expect("second"),
            2
        );

        assert_eq!(
            read_version(dir.path(), "relatorio", 1).expect("v1"),
            "primeira"
        );
        assert_eq!(
            read_version(dir.path(), "relatorio", 2).expect("v2"),
            "segunda"
        );
        let mut names: Vec<String> = fs::read_dir(
            dir.path()
                .join(ARTIFACTS_DIR)
                .join("relatorio")
                .join(VERSIONS_DIR),
        )
        .expect("versions")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
        names.sort();
        assert_eq!(names, ["000001.md", "000002.md"]);
    }

    #[test]
    fn a_publish_from_an_old_head_is_refused_and_writes_nothing() {
        let dir = bot();
        publish(dir.path(), "pagina", "v1", None).expect("first");

        assert!(matches!(
            publish(dir.path(), "pagina", "de outro", None),
            Err(ArtifactError::Conflict { current: Some(1) })
        ));
        assert_eq!(head(dir.path(), "pagina").expect("head"), Some(1));
        assert!(read_version(dir.path(), "pagina", 2).is_err());
    }

    #[test]
    fn publishes_racing_from_the_same_head_keep_exactly_one() {
        let dir = bot();
        let outcomes: Vec<Result<u32, ArtifactError>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|index| {
                    let root = dir.path().to_path_buf();
                    scope.spawn(move || publish(&root, "corrida", &format!("texto {index}"), None))
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("no thread panics"))
                .collect()
        });

        assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
        assert!(
            outcomes
                .iter()
                .filter_map(|outcome| outcome.as_ref().err())
                .all(|error| matches!(error, ArtifactError::Conflict { current: Some(1) }))
        );
        assert_eq!(head(dir.path(), "corrida").expect("head"), Some(1));
    }

    #[test]
    fn a_draft_waits_apart_from_the_versions_and_is_accepted_by_its_id() {
        let dir = bot();
        publish(dir.path(), "guia", "v1", None).expect("first");
        let draft = propose_draft(
            dir.path(),
            "guia",
            "v2 proposta",
            Some(1),
            vec!["c1".into()],
        )
        .expect("proposed");

        assert_eq!(
            head(dir.path(), "guia").expect("head"),
            Some(1),
            "not a version yet"
        );
        assert_eq!(
            accept_draft(dir.path(), "guia", &draft.id, Some(1)).expect("accepted"),
            2
        );
        assert_eq!(
            read_version(dir.path(), "guia", 2).expect("v2"),
            "v2 proposta"
        );
        assert_eq!(snapshot(dir.path(), "guia").expect("snapshot").draft, None);
    }

    #[test]
    fn a_second_draft_never_overwrites_a_waiting_one() {
        let dir = bot();
        publish(dir.path(), "guia", "v1", None).expect("first");
        let first = propose_draft(dir.path(), "guia", "um", Some(1), vec![]).expect("first draft");

        assert!(matches!(
            propose_draft(dir.path(), "guia", "dois", Some(1), vec![]),
            Err(ArtifactError::DraftExists { id }) if id == first.id
        ));
        assert_eq!(
            snapshot(dir.path(), "guia").expect("snapshot").draft,
            Some(first)
        );
    }

    #[test]
    fn a_draft_based_on_an_old_head_is_refused_when_proposed_and_when_accepted() {
        let dir = bot();
        publish(dir.path(), "guia", "v1", None).expect("first");
        assert!(matches!(
            propose_draft(dir.path(), "guia", "x", None, vec![]),
            Err(ArtifactError::Conflict { current: Some(1) })
        ));

        let draft = propose_draft(dir.path(), "guia", "x", Some(1), vec![]).expect("proposed");
        publish(dir.path(), "guia", "v2 de outra revisão", Some(1)).expect("another revision");

        assert!(matches!(
            accept_draft(dir.path(), "guia", &draft.id, Some(2)),
            Err(ArtifactError::Conflict { current: Some(2) })
        ));
        assert_eq!(
            snapshot(dir.path(), "guia").expect("snapshot").draft,
            Some(draft),
            "the draft the person looked at stays"
        );
    }

    #[test]
    fn accepting_or_discarding_a_draft_the_person_did_not_see_changes_nothing() {
        let dir = bot();
        publish(dir.path(), "guia", "v1", None).expect("first");
        let seen = propose_draft(dir.path(), "guia", "visto", Some(1), vec![]).expect("proposed");

        assert!(matches!(
            accept_draft(dir.path(), "guia", "outro", Some(1)),
            Err(ArtifactError::DraftChanged { current: Some(id) }) if id == seen.id
        ));
        assert!(matches!(
            discard_draft(dir.path(), "guia", "outro"),
            Err(ArtifactError::DraftChanged { .. })
        ));
        assert_eq!(
            snapshot(dir.path(), "guia").expect("snapshot").draft,
            Some(seen.clone())
        );

        discard_draft(dir.path(), "guia", &seen.id).expect("discarded");
        discard_draft(dir.path(), "guia", &seen.id).expect("already gone is fine");
        assert_eq!(head(dir.path(), "guia").expect("head"), Some(1));
    }

    #[test]
    fn comments_belong_to_a_version_and_are_checked() {
        let dir = bot();
        publish(dir.path(), "guia", "v1", None).expect("first");

        let comment = add_comment(dir.path(), "guia", 1, "  mais curto  ").expect("commented");
        assert_eq!(comment.text, "mais curto");
        assert_eq!(comment.version, 1);
        assert!(matches!(
            add_comment(dir.path(), "guia", 2, "versão que não existe"),
            Err(ArtifactError::UnknownVersion(2))
        ));
        assert!(matches!(
            add_comment(dir.path(), "guia", 1, "   "),
            Err(ArtifactError::InvalidComment)
        ));
        assert!(matches!(
            add_comment(dir.path(), "guia", 1, &"x".repeat(MAX_COMMENT + 1)),
            Err(ArtifactError::InvalidComment)
        ));
        assert_eq!(
            snapshot(dir.path(), "guia").expect("snapshot").comments,
            vec![comment]
        );
    }

    #[test]
    fn a_name_that_could_leave_the_folder_or_a_text_too_long_is_refused() {
        let dir = bot();
        for bad in [
            "",
            "../fora",
            "a/b",
            "Maiuscula",
            "com.ponto",
            &"a".repeat(41),
        ] {
            assert!(
                matches!(
                    publish(dir.path(), bad, "x", None),
                    Err(ArtifactError::InvalidName)
                ),
                "{bad:?}"
            );
        }
        assert!(matches!(
            publish(dir.path(), "longo", &"x".repeat(MAX_TEXT + 1), None),
            Err(ArtifactError::TooLarge)
        ));
        assert!(
            !dir.path().join(ARTIFACTS_DIR).exists(),
            "nothing was written"
        );
    }

    #[test]
    fn an_unknown_version_is_named_as_such() {
        let dir = bot();
        publish(dir.path(), "mapa", "um", None).expect("first");
        assert!(matches!(
            read_version(dir.path(), "mapa", 3),
            Err(ArtifactError::UnknownVersion(3))
        ));
    }
}
