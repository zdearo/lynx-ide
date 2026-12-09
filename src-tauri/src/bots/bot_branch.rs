//! Branching a bot's conversation: a new thread that starts with the history up to one message. The source
//! thread is only read, never written, so the original conversation stays as it was. The new thread's
//! `origin.json` says where it came from; a thread without one is an ordinary thread, or a branch that did not
//! finish.
//!
//! A branch request carries an id the caller chose. The same id asked again gives back the thread it made, so
//! a repeated click or a retry after a lost answer never makes a second thread. The id is only ever kept for
//! the same source and message: reusing it for another branch is refused.
//!
//! The copy is what a reader of the source would see as conversation: replies that did not come are left out,
//! and access requests are taken off, since a card answered in the copy would be decided against the copy's
//! thread. A bot with confidential sources cannot branch at all: the caller says so, and nothing is copied.

// shortcut: nothing calls this yet; the IPC command that starts a branch will, so drop this allow then.
#![allow(dead_code)]

use crate::unix_secs::UnixSecs;
use std::io;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use super::bot_conversation::{self, Author, ChatMessage};
use super::bot_folder::BotError;
use super::bot_thread::{self, ThreadSummary};
use crate::private_file;

const ORIGIN_FILE: &str = "origin.json";
const REQUESTS_FILE: &str = "branch-requests.json";
/// The most recent branch requests kept per bot. An older one asked again would branch once more.
const MAX_REQUESTS: usize = 500;
const MAX_REQUEST_ID: usize = 64;

/// Every branch in this process goes through this lock: the record of a request is read, checked and
/// written before any thread is made, so two asks with one id never both make a thread.
static BRANCHES: Mutex<()> = Mutex::new(());

#[derive(Debug, thiserror::Error)]
pub enum BranchError {
    #[error("the message is not in this conversation")]
    MessageNotFound,
    #[error(
        "the message id is in this conversation more than once, so the branch point is unclear"
    )]
    AmbiguousMessage,
    #[error("only a message the person or the bot wrote can start a branch")]
    NotBranchable,
    #[error("this bot has confidential sources, so its conversation cannot be copied")]
    Confidential,
    #[error("a branch request needs 1 to 64 characters: letters, digits and hyphens")]
    InvalidRequest,
    #[error("that request id was already used for another branch")]
    RequestReused,
    #[error("the origin of the thread cannot be read: {0}")]
    Origin(#[from] serde_json::Error),
    #[error("could not write the branch: {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Bot(#[from] BotError),
}

/// Where a branched thread came from. Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    /// The thread the history was copied from. It may have been deleted since.
    pub thread: String,
    /// The message the copy ends with, under the id it had in the source.
    pub message: String,
    pub at: UnixSecs,
}

/// A branch request the bot remembers: which thread it made, for which source message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    request: String,
    source: String,
    message: String,
    thread: String,
}

/// The history up to and including `message`, oldest first, as a copy: the same ids and text, without the
/// replies that did not come, without access requests and without the speaker. Refuses a message that is not
/// there, one that appears twice, and a reply that did not come, which is not a point to continue from.
pub fn history_until(
    history: &[ChatMessage],
    message: &str,
) -> Result<Vec<ChatMessage>, BranchError> {
    let mut found = history
        .iter()
        .enumerate()
        .filter(|(_, turn)| turn.id == message);
    let (index, turn) = found.next().ok_or(BranchError::MessageNotFound)?;
    if found.next().is_some() {
        return Err(BranchError::AmbiguousMessage);
    }
    if turn.author == Author::Error {
        return Err(BranchError::NotBranchable);
    }
    Ok(history[..=index]
        .iter()
        .filter(|turn| turn.author != Author::Error)
        .map(|turn| ChatMessage {
            request: None,
            speaker: None,
            ..turn.clone()
        })
        .collect())
}

/// Starts a thread from `source`'s history up to `message`, and records the origin. `confidential` is decided
/// by the caller, and true refuses before anything is written. `request` makes the call idempotent: asked
/// again with the same request for the same message, it returns the thread the first call made. A failed
/// write leaves no thread behind that the record points to as finished.
pub fn branch(
    bot_dir: &Path,
    source: &str,
    message: &str,
    confidential: bool,
    request: &str,
) -> Result<ThreadSummary, BranchError> {
    if confidential {
        return Err(BranchError::Confidential);
    }
    if !valid_request(request) {
        return Err(BranchError::InvalidRequest);
    }
    let _branching = lock();
    let mut asked = read_requests(bot_dir)?;
    if let Some(earlier) = asked.iter().find(|asked| asked.request == request).cloned() {
        if earlier.source != source || earlier.message != message {
            return Err(BranchError::RequestReused);
        }
        if let Some(summary) = finished(bot_dir, &earlier.thread)? {
            return Ok(summary);
        }
        // The earlier attempt did not finish: its thread is dropped, and this one makes the branch again.
        let _ = bot_thread::delete(bot_dir, &earlier.thread);
        asked.retain(|asked| asked.request != request);
    }

    let source_dir = bot_thread::dir(bot_dir, source)?;
    let copied = history_until(&bot_conversation::read(&source_dir)?, message)?;
    let created = bot_thread::create(bot_dir)?;
    asked.push(Asked {
        request: request.to_owned(),
        source: source.to_owned(),
        message: message.to_owned(),
        thread: created.id.clone(),
    });
    while asked.len() > MAX_REQUESTS {
        asked.remove(0);
    }
    if let Err(error) = write_requests(bot_dir, &asked) {
        let _ = bot_thread::delete(bot_dir, &created.id);
        return Err(error);
    }

    let target = bot_thread::dir(bot_dir, &created.id)?;
    let origin = Origin {
        thread: source.to_owned(),
        message: message.to_owned(),
        at: UnixSecs::now(),
    };
    // The origin is written last: a thread that has one is finished, and one that does not is retried.
    let written = copied
        .iter()
        .filter_map(|message| message.image.as_ref())
        .try_for_each(|image| super::bot_image::copy(&source_dir, &target, image))
        .and_then(|()| bot_conversation::write(&target, &copied))
        .map_err(BranchError::from)
        .and_then(|()| write_origin(&target, &origin));
    if let Err(error) = written {
        let _ = bot_thread::delete(bot_dir, &created.id);
        return Err(error);
    }

    // Titled as a new thread would be, from the first thing the person wrote.
    if let Some(first) = copied.iter().find(|turn| turn.author == Author::User) {
        bot_thread::title_from_first_message(bot_dir, &created.id, &first.text);
    }
    Ok(bot_thread::list(bot_dir)?
        .into_iter()
        .find(|thread| thread.id == created.id)
        .unwrap_or(created))
}

/// Where a thread came from, if it was branched. A thread made any other way has none.
pub fn origin_of(bot_dir: &Path, thread: &str) -> Result<Option<Origin>, BranchError> {
    let dir = bot_thread::dir(bot_dir, thread)?;
    match std::fs::read_to_string(dir.join(ORIGIN_FILE)) {
        Ok(text) => Ok(Some(serde_json::from_str(&text)?)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// The summary of a thread whose branch finished, or `None` when it is gone or unfinished.
fn finished(bot_dir: &Path, thread: &str) -> Result<Option<ThreadSummary>, BranchError> {
    match origin_of(bot_dir, thread) {
        Ok(Some(_)) => Ok(bot_thread::list(bot_dir)?
            .into_iter()
            .find(|summary| summary.id == thread)),
        Ok(None) | Err(BranchError::Bot(BotError::UnknownThread)) => Ok(None),
        Err(error) => Err(error),
    }
}

fn lock() -> MutexGuard<'static, ()> {
    BRANCHES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn valid_request(request: &str) -> bool {
    !request.is_empty()
        && request.len() <= MAX_REQUEST_ID
        && request
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn read_requests(bot_dir: &Path) -> Result<Vec<Asked>, BranchError> {
    match std::fs::read_to_string(bot_dir.join(REQUESTS_FILE)) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

fn write_requests(bot_dir: &Path, asked: &[Asked]) -> Result<(), BranchError> {
    let text = serde_json::to_string_pretty(asked)?;
    private_file::write(&bot_dir.join(REQUESTS_FILE), text.as_bytes())?;
    Ok(())
}

fn write_origin(dir: &Path, origin: &Origin) -> Result<(), BranchError> {
    let text = serde_json::to_string_pretty(origin)?;
    private_file::write(&dir.join(ORIGIN_FILE), text.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::bot_folder::BotFolder;
    use std::fs;
    use tempfile::TempDir;

    fn bots_dir(dir: &TempDir) -> std::path::PathBuf {
        BotFolder::open(&dir.path().join("bots"), "ada")
            .expect("the folder opens")
            .dir()
            .to_path_buf()
    }

    fn message(id: &str, author: Author, text: &str) -> ChatMessage {
        ChatMessage::with_id(id, author, text)
    }

    /// A source thread with `turns` written to it.
    fn source_with(bot: &Path, turns: &[ChatMessage]) -> String {
        let source = bot_thread::create(bot).expect("source");
        let dir = bot_thread::dir(bot, &source.id).expect("dir");
        bot_conversation::append(&dir, turns).expect("saved");
        source.id
    }

    fn thread_count(bot: &Path) -> usize {
        bot_thread::list(bot).expect("list").len()
    }

    #[test]
    fn the_copy_ends_at_the_chosen_message_and_keeps_the_ids() {
        let history = [
            message("a", Author::User, "oi"),
            message("b", Author::Bot, "olá"),
            message("c", Author::User, "depois"),
        ];

        let copied = history_until(&history, "b").expect("copies");

        let ids: Vec<&str> = copied.iter().map(|turn| turn.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(copied[1].text, "olá");
    }

    #[test]
    fn a_message_not_in_the_conversation_is_refused() {
        let history = [message("a", Author::User, "oi")];
        assert!(matches!(
            history_until(&history, "zzz"),
            Err(BranchError::MessageNotFound)
        ));
        assert!(matches!(
            history_until(&[], "a"),
            Err(BranchError::MessageNotFound)
        ));
    }

    #[test]
    fn an_id_that_appears_twice_is_refused_as_ambiguous() {
        let history = [
            message("a", Author::User, "oi"),
            message("a", Author::Bot, "olá"),
        ];
        assert!(matches!(
            history_until(&history, "a"),
            Err(BranchError::AmbiguousMessage)
        ));
    }

    #[test]
    fn an_error_is_not_a_branch_point_and_is_not_copied_before_one() {
        let history = [
            message("a", Author::User, "oi"),
            message("e", Author::Error, "Claude did not answer."),
            message("b", Author::User, "de novo"),
        ];
        assert!(matches!(
            history_until(&history, "e"),
            Err(BranchError::NotBranchable)
        ));

        let copied = history_until(&history, "b").expect("copies");
        let ids: Vec<&str> = copied.iter().map(|turn| turn.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"], "the reply that did not come stays behind");
    }

    #[test]
    fn access_requests_and_speakers_are_left_out_of_the_copy() {
        use crate::bots::bot_access::AccessRequest;
        let asked = message("r", Author::Bot, "Preciso ler o projeto.")
            .spoken_by("ada")
            .requesting(AccessRequest {
                items: vec!["minha-cli *".to_owned()],
                ..Default::default()
            });
        let history = [asked];
        assert!(history[0].request.is_some(), "the source has the card");

        let copied = history_until(&history, "r").expect("copies");

        assert!(copied[0].request.is_none());
        assert_eq!(copied[0].speaker, None);
        assert_eq!(copied[0].text, "Preciso ler o projeto.");
    }

    #[test]
    fn a_branch_is_a_new_thread_with_the_history_and_its_origin() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let source = source_with(
            &bot,
            &[
                message("a", Author::User, "revisa o botão de copiar"),
                message("b", Author::Bot, "feito, falta o teste"),
                message("c", Author::User, "agora o outro ponto"),
            ],
        );
        let source_dir = bot_thread::dir(&bot, &source).expect("dir");
        let before = bot_conversation::read(&source_dir).expect("read");

        let made = branch(&bot, &source, "b", false, "req-1").expect("branches");

        assert_ne!(made.id, source);
        let target = bot_thread::dir(&bot, &made.id).expect("new dir");
        let texts: Vec<String> = bot_conversation::read(&target)
            .expect("read")
            .into_iter()
            .map(|turn| turn.text)
            .collect();
        assert_eq!(texts, ["revisa o botão de copiar", "feito, falta o teste"]);
        assert_eq!(
            bot_conversation::read(&source_dir).expect("read"),
            before,
            "the source conversation is untouched"
        );
        let origin = origin_of(&bot, &made.id)
            .expect("reads")
            .expect("the branch records where it came from");
        assert_eq!(origin.thread, source);
        assert_eq!(origin.message, "b");
        assert_eq!(origin_of(&bot, &source).expect("reads"), None);
        assert_eq!(made.title, "revisa o botão de copiar");
    }

    #[test]
    fn the_same_request_gives_back_the_same_thread_and_makes_no_second_one() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let source = source_with(&bot, &[message("a", Author::User, "oi")]);

        let first = branch(&bot, &source, "a", false, "clique-1").expect("first");
        let again = branch(&bot, &source, "a", false, "clique-1").expect("again");

        assert_eq!(first, again);
        assert_eq!(thread_count(&bot), 2, "the source and one branch");
    }

    #[test]
    fn requests_from_several_threads_at_once_make_one_branch() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let source = source_with(&bot, &[message("a", Author::User, "oi")]);

        let ids: Vec<String> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..6)
                .map(|_| {
                    let (bot, source) = (bot.clone(), source.clone());
                    scope.spawn(move || {
                        branch(&bot, &source, "a", false, "duplo")
                            .expect("branches")
                            .id
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("no thread panics"))
                .collect()
        });

        assert!(ids.iter().all(|id| *id == ids[0]));
        assert_eq!(thread_count(&bot), 2);
    }

    #[test]
    fn a_request_id_reused_for_another_message_is_refused() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let source = source_with(
            &bot,
            &[
                message("a", Author::User, "oi"),
                message("b", Author::Bot, "olá"),
            ],
        );
        branch(&bot, &source, "a", false, "req").expect("first");

        assert!(matches!(
            branch(&bot, &source, "b", false, "req"),
            Err(BranchError::RequestReused)
        ));
        assert_eq!(thread_count(&bot), 2);
    }

    #[test]
    fn an_unfinished_branch_is_made_again_under_the_same_request() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let source = source_with(&bot, &[message("a", Author::User, "oi")]);
        let broken = branch(&bot, &source, "a", false, "req").expect("first");
        // A crash after the copy and before the origin: the thread has no origin, so it is not finished.
        fs::remove_file(
            bot_thread::dir(&bot, &broken.id)
                .expect("dir")
                .join(ORIGIN_FILE),
        )
        .expect("removed");

        let retried = branch(&bot, &source, "a", false, "req").expect("retried");

        assert_ne!(retried.id, broken.id, "the unfinished one is dropped");
        assert!(origin_of(&bot, &retried.id).expect("reads").is_some());
        assert_eq!(thread_count(&bot), 2);
    }

    #[test]
    fn a_request_id_must_be_short_and_plain() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let source = source_with(&bot, &[message("a", Author::User, "oi")]);
        for bad in ["", "../x", "com espaço", &"a".repeat(65)] {
            assert!(
                matches!(
                    branch(&bot, &source, "a", false, bad),
                    Err(BranchError::InvalidRequest)
                ),
                "{bad:?}"
            );
        }
        assert_eq!(thread_count(&bot), 1);
    }

    #[test]
    fn a_protected_bot_branches_nothing() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let source = source_with(&bot, &[message("a", Author::User, "segredo")]);

        assert!(matches!(
            branch(&bot, &source, "a", true, "req"),
            Err(BranchError::Confidential)
        ));
        assert_eq!(thread_count(&bot), 1, "no thread was made");
    }

    #[test]
    fn a_source_that_is_not_a_thread_is_refused_and_nothing_is_made() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let real = bot_thread::create(&bot).expect("real");

        assert!(matches!(
            branch(&bot, "../..", "a", false, "req"),
            Err(BranchError::Bot(BotError::UnknownThread))
        ));
        assert_eq!(bot_thread::list(&bot).expect("list")[0].id, real.id);
        assert_eq!(thread_count(&bot), 1);
    }

    #[test]
    fn a_message_missing_from_the_source_makes_no_thread() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let source = bot_thread::create(&bot).expect("source");

        assert!(matches!(
            branch(&bot, &source.id, "nao-existe", false, "req"),
            Err(BranchError::MessageNotFound)
        ));
        assert_eq!(thread_count(&bot), 1);
    }

    #[test]
    fn an_older_thread_without_an_origin_reads_as_none() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let thread = bot_thread::create(&bot).expect("thread");

        assert_eq!(origin_of(&bot, &thread.id).expect("reads"), None);
    }

    #[test]
    fn a_broken_origin_file_is_an_error_and_not_read_as_none() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = bots_dir(&dir);
        let thread = bot_thread::create(&bot).expect("thread");
        let file = bot_thread::dir(&bot, &thread.id)
            .expect("dir")
            .join(ORIGIN_FILE);
        fs::write(&file, "não é json").expect("written");

        assert!(matches!(
            origin_of(&bot, &thread.id),
            Err(BranchError::Origin(_))
        ));
    }
}
