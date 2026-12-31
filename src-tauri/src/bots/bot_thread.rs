//! A bot's threads: separate conversations with the same bot. Each lives in
//! `bots/<id>/threads/<thread>/`, with its own history and a `thread.json` holding its
//! title. What belongs to the bot (its instructions, memory, skills, commands) is shared by all of
//! its threads. A thread with no title yet shows as untitled, and takes its title from its first message.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

use super::bot_access::AccessState;
use super::bot_conversation::{self, Author};
use super::bot_folder::BotError;
use super::conversation_key::ConversationKey;
use crate::persistence::ChatActivity;
use crate::private_file;
use crate::unix_secs::UnixSecs;

const THREADS_DIR: &str = "threads";
const META_FILE: &str = "thread.json";
const MAIN_FILE: &str = "main-thread";
const MAX_TITLE: usize = 60;
/// How much of a first message becomes the title.
const TITLE_FROM_MESSAGE: usize = 40;

/// A thread as the screen lists it. Times are Unix seconds; `title` is empty until it has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub id: String,
    pub title: String,
    pub created_at: UnixSecs,
    pub updated_at: UnixSecs,
    /// The bot's main conversation, the one picking the bot opens.
    #[serde(default)]
    pub main: bool,
}

/// A short, plain text preview across a bot's direct conversations.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotMessagePreview {
    pub bot: String,
    pub thread: String,
    pub author: Author,
    pub text: String,
    pub at: UnixSecs,
    /// The conversations with a request the person has not answered, so the bot says it needs them
    /// before any of them is opened.
    pub pending: Vec<String>,
}

/// Omit Lynx's presentation blocks before flattening the Markdown into a sidebar line.
fn preview_text(text: &str, author: Author) -> String {
    let mut fence = None;
    text.lines()
        .filter(|line| {
            if author != Author::Bot {
                return true;
            }
            let body = line.trim_start_matches(' ');
            if line.len() - body.len() > 3 {
                return !fence.is_some_and(|(_, _, hidden)| hidden);
            }
            let marker = body.as_bytes().first().copied();
            let length = body
                .bytes()
                .take_while(|byte| Some(*byte) == marker)
                .count();
            let is_fence = length >= 3 && matches!(marker, Some(b'`' | b'~'));
            if let Some((opening, width, hidden)) = fence {
                if is_fence
                    && marker == opening
                    && length >= width
                    && body[length..].trim().is_empty()
                {
                    fence = None;
                }
                return !hidden;
            }
            if is_fence {
                let info = body[length..].trim();
                let hidden = matches!(info, "lynx-ui" | "lynx-progress");
                fence = Some((marker, length, hidden));
                return !hidden;
            }
            true
        })
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn latest_message(bot_dir: &Path, bot: String) -> Option<BotMessagePreview> {
    let (thread, message) = ids(bot_dir)
        .into_iter()
        .filter_map(|thread| {
            let dir = dir(bot_dir, &thread).ok()?;
            let message = bot_conversation::latest_visible(&dir).ok()??;
            Some((thread, message))
        })
        .max_by_key(|(_, message)| message.at)?;
    Some(preview(
        bot,
        thread,
        message.author,
        &message.text,
        message.at,
        message.image.is_some(),
    ))
}

/// One sidebar line out of a message.
fn preview(
    bot: String,
    thread: String,
    author: Author,
    text: &str,
    at: UnixSecs,
    image: bool,
) -> BotMessagePreview {
    let plain = preview_text(text, author);
    let mut chars = if plain.is_empty() && image {
        "Image attachment"
    } else {
        &plain
    }
    .chars();
    let mut text: String = chars.by_ref().take(160).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    BotMessagePreview {
        bot,
        thread,
        author,
        text,
        at,
        pending: Vec::new(),
    }
}

/// The keys of the bot's threads that hold an unanswered request.
pub(super) fn pending_threads(bot_dir: &Path, bot: &str) -> Vec<String> {
    ids(bot_dir)
        .into_iter()
        .filter(|thread| {
            let Ok(dir) = dir(bot_dir, thread) else {
                return false;
            };
            // The pending requests come with any page, even a page of one.
            bot_conversation::page(&dir, None, 1).is_ok_and(|page| {
                page.messages
                    .iter()
                    .chain(&page.pending_requests)
                    .any(|message| {
                        message
                            .request
                            .as_ref()
                            .is_some_and(|request| request.state == AccessState::Pending)
                    })
            })
        })
        .map(|thread| key_of(bot, &thread))
        .collect()
}

/// The bot's threads as the chat core sees them: its history says when each was last active, and
/// names one that has no title yet.
pub fn with_chat_activity(
    mut threads: Vec<ThreadSummary>,
    bot: &str,
    chats: &[ChatActivity],
) -> Vec<ThreadSummary> {
    for thread in &mut threads {
        let key = key_of(bot, &thread.id);
        let Some(chat) = chats.iter().find(|chat| chat.id == key) else {
            continue;
        };
        if thread.title.is_empty() {
            thread.title = chat.title.chars().take(MAX_TITLE).collect();
        }
        thread.updated_at = thread.updated_at.max(secs(chat.at));
    }
    threads.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then(b.created_at.cmp(&a.created_at))
    });
    threads
}

/// The preview of the latest thing said in the chat core, if it is newer than `saved`.
pub fn latest_preview(
    saved: Option<BotMessagePreview>,
    bot: &str,
    chats: &[ChatActivity],
) -> Option<BotMessagePreview> {
    let latest = chats
        .iter()
        .filter(|chat| chat.last.is_some())
        .max_by_key(|chat| chat.at);
    let said = latest.and_then(|chat| {
        let (kind, text) = chat.last.as_ref()?;
        let author = match kind.as_str() {
            "user" => Author::User,
            "error" => Author::Error,
            _ => Author::Bot,
        };
        let thread = chat.id.rsplit(':').next()?.to_owned();
        Some(preview(
            bot.to_owned(),
            thread,
            author,
            text,
            secs(chat.at),
            text.is_empty(),
        ))
    });
    match (said, saved) {
        (Some(said), Some(saved)) if saved.at > said.at => Some(saved),
        (said, saved) => said.or(saved),
    }
}

fn secs(millis: i64) -> UnixSecs {
    UnixSecs::new(u32::try_from(millis / 1000).unwrap_or_default())
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Meta {
    title: String,
    created_at: UnixSecs,
}

/// The key a thread's events and conversation go by on the screen.
/// Marks the main thread among `threads`, listed the most recently active first. A bot with none yet,
/// or whose main one is gone, takes the latest that the person started.
pub fn mark_main(bot_dir: &Path, threads: &mut [ThreadSummary]) {
    let path = bot_dir.join(MAIN_FILE);
    let kept = fs::read_to_string(&path).unwrap_or_default();
    let found = threads
        .iter()
        .position(|thread| thread.id == kept.trim())
        .or_else(|| {
            threads
                .iter()
                .position(|thread| !thread.id.starts_with("auto-"))
        });
    let Some(thread) = found.map(|at| &mut threads[at]) else {
        return;
    };
    thread.main = true;
    if thread.id != kept.trim()
        && let Err(error) = private_file::write(&path, thread.id.as_bytes())
    {
        log::error!("could not keep a bot's main thread: {error}");
    }
}

/// The bot's main thread, made when it has none.
pub fn main_of(bot_dir: &Path) -> Result<String, BotError> {
    let mut threads = list(bot_dir)?;
    mark_main(bot_dir, &mut threads);
    let at = threads.iter().position(|thread| thread.main).unwrap_or(0);
    Ok(threads.swap_remove(at).id)
}

pub fn key_of(bot: &str, thread: &str) -> String {
    ConversationKey::Thread {
        bot: bot.to_owned(),
        thread: thread.to_owned(),
    }
    .to_string()
}

/// The folder of a thread that exists. An id that is not one of ours never reaches outside `threads/`.
pub fn dir(bot_dir: &Path, thread: &str) -> Result<PathBuf, BotError> {
    if !valid_id(thread) {
        return Err(BotError::UnknownThread);
    }
    let dir = bot_dir.join(THREADS_DIR).join(thread);
    if !dir.join(META_FILE).is_file() {
        return Err(BotError::UnknownThread);
    }
    Ok(dir)
}

/// The bot's threads, the most recently active first. A bot with none gets its first one, so a chat
/// always has somewhere to write.
pub fn list(bot_dir: &Path) -> Result<Vec<ThreadSummary>, BotError> {
    let mut threads = read_all(bot_dir);
    if threads.is_empty() {
        threads.push(create(bot_dir)?);
    }
    threads.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then(b.created_at.cmp(&a.created_at))
    });
    Ok(threads)
}

/// Starts a new, untitled thread.
pub fn create(bot_dir: &Path) -> Result<ThreadSummary, BotError> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    create_with_id(bot_dir, id, "")
}

pub(super) fn create_trigger(
    bot_dir: &Path,
    job: &str,
    title: &str,
) -> Result<ThreadSummary, BotError> {
    let id = format!("auto-{job}");
    if !super::conversation_key::trigger_thread_id(&id) {
        return Err(BotError::UnknownThread);
    }
    create_with_id(bot_dir, id, title)
}

fn create_with_id(bot_dir: &Path, id: String, title: &str) -> Result<ThreadSummary, BotError> {
    if title.chars().count() > MAX_TITLE {
        return Err(BotError::InvalidThreadTitle);
    }
    let dir = bot_dir.join(THREADS_DIR).join(&id);
    fs::create_dir_all(bot_dir.join(THREADS_DIR))?;
    fs::create_dir(&dir)?;
    let now = UnixSecs::now();
    write_meta(
        &dir,
        &Meta {
            title: title.to_owned(),
            created_at: now,
        },
    )?;
    Ok(ThreadSummary {
        id,
        title: title.to_owned(),
        created_at: now,
        updated_at: now,
        main: false,
    })
}

/// The folder of a conversation that arrived from another machine, if it has none yet.
pub fn adopt(bot_dir: &Path, thread: &str, title: &str) -> Result<(), BotError> {
    if !valid_id(thread) {
        return Err(BotError::UnknownThread);
    }
    if dir(bot_dir, thread).is_err() {
        create_with_id(
            bot_dir,
            thread.to_owned(),
            &title.chars().take(MAX_TITLE).collect::<String>(),
        )?;
    }
    Ok(())
}

/// Gives a thread a title. A blank one makes it untitled again.
pub fn rename(bot_dir: &Path, thread: &str, title: &str) -> Result<ThreadSummary, BotError> {
    let title = title.trim();
    if title.chars().count() > MAX_TITLE {
        return Err(BotError::InvalidThreadTitle);
    }
    let dir = dir(bot_dir, thread)?;
    let mut meta = read_meta(&dir).ok_or(BotError::UnknownThread)?;
    title.clone_into(&mut meta.title);
    write_meta(&dir, &meta)?;
    summary(thread, &dir).ok_or(BotError::UnknownThread)
}

/// Titles a thread from its first message, once. A thread the person already titled keeps its title.
pub fn title_from_first_message(bot_dir: &Path, thread: &str, message: &str) {
    let Ok(dir) = dir(bot_dir, thread) else {
        return;
    };
    let Some(mut meta) = read_meta(&dir) else {
        return;
    };
    if !meta.title.is_empty() {
        return;
    }
    let first = message
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    let words = first.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = words.chars().take(TITLE_FROM_MESSAGE).collect();
    meta.title = if words.chars().count() > TITLE_FROM_MESSAGE {
        format!("{}…", cut.trim_end())
    } else {
        cut
    };
    let _ = write_meta(&dir, &meta);
}

/// Removes a thread with its conversation. The bot's other threads are untouched.
pub fn delete(bot_dir: &Path, thread: &str) -> Result<(), BotError> {
    fs::remove_dir_all(dir(bot_dir, thread)?)?;
    Ok(())
}

/// The thread that was active last, for what the bot does on its own: it answers there.
pub fn latest(bot_dir: &Path) -> Result<String, BotError> {
    Ok(list(bot_dir)?.remove(0).id)
}

/// The ids of the bot's threads, in no order. Unlike `list`, it makes no thread.
pub fn ids(bot_dir: &Path) -> Vec<String> {
    read_all(bot_dir)
        .into_iter()
        .map(|thread| thread.id)
        .collect()
}

fn read_all(bot_dir: &Path) -> Vec<ThreadSummary> {
    let Ok(entries) = fs::read_dir(bot_dir.join(THREADS_DIR)) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let id = entry.file_name().to_string_lossy().into_owned();
            if valid_id(&id) {
                summary(&id, &entry.path())
            } else {
                None
            }
        })
        .collect()
}

fn summary(id: &str, dir: &Path) -> Option<ThreadSummary> {
    let meta = read_meta(dir)?;
    // A failed read falls back to the folder's own time, never to the epoch: a thread whose
    // meta has no creation time (0) would otherwise sort as the oldest forever.
    let updated = match bot_conversation::updated_at(dir) {
        Ok(Some(at)) => at,
        Ok(None) => meta.created_at,
        Err(error) => {
            log::warn!("thread {id}: could not read its last activity: {error}");
            folder_time(dir).unwrap_or(meta.created_at)
        }
    };
    let updated = updated
        .max(meta.created_at)
        .max(folder_time(dir).unwrap_or(meta.created_at));
    Some(ThreadSummary {
        id: id.to_owned(),
        title: meta.title,
        created_at: meta.created_at,
        updated_at: updated,
        main: false,
    })
}

fn folder_time(dir: &Path) -> Option<UnixSecs> {
    fs::metadata(dir)
        .and_then(|meta| meta.modified())
        .ok()
        .map(UnixSecs::from_system_time)
}

fn read_meta(dir: &Path) -> Option<Meta> {
    serde_json::from_str(&fs::read_to_string(dir.join(META_FILE)).ok()?).ok()
}

fn write_meta(dir: &Path, meta: &Meta) -> io::Result<()> {
    let text = serde_json::to_string_pretty(meta).map_err(io::Error::other)?;
    private_file::write(&dir.join(META_FILE), text.as_bytes())
}

/// 32 lowercase hex digits: what `create` makes, and nothing that could name another folder.
fn valid_id(id: &str) -> bool {
    (id.len() == 32 && id.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')))
        || super::conversation_key::trigger_thread_id(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn bot() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    #[test]
    fn previews_skip_bot_widgets_but_preserve_code_samples_and_user_text() {
        let reply = "Choose.\n```lynx-ui\n{ \"root\": \"form\" }\n```\n~~~lynx-progress\nDetails\n~~~\nDone.";
        assert_eq!(preview_text(reply, Author::Bot), "Choose. Done.");
        assert!(preview_text(reply, Author::User).contains("root"));
        assert_eq!(preview_text("Ready.\n```lynx-ui\n{", Author::Bot), "Ready.");
        assert_eq!(
            preview_text("````md\n```lynx-ui\nExample\n```\n````", Author::Bot),
            "````md ```lynx-ui Example ``` ````"
        );
    }

    #[test]
    fn the_chat_names_orders_and_previews_the_threads_it_holds() {
        let dir = bot();
        let old = create(dir.path()).expect("old");
        let new = create(dir.path()).expect("new");
        let chats = [ChatActivity {
            id: key_of("ada", &old.id),
            title: "Fix the tests".to_owned(),
            at: (i64::from(new.updated_at.get()) + 60) * 1000,
            last: Some(("assistant".to_owned(), "Done.".to_owned())),
        }];

        let listed = with_chat_activity(list(dir.path()).expect("list"), "ada", &chats);

        assert_eq!(listed[0].id, old.id);
        assert_eq!(listed[0].title, "Fix the tests");
        let preview = latest_preview(None, "ada", &chats).expect("preview");
        assert_eq!((preview.thread, preview.text.as_str()), (old.id, "Done."));
        assert_eq!(preview.author, Author::Bot);
    }

    #[test]
    fn a_bot_with_no_thread_gets_its_first_one_untitled() {
        let dir = bot();

        let listed = list(dir.path()).expect("list");

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title, "");
        let again = list(dir.path()).expect("again");
        assert_eq!(again.len(), 1, "asking twice makes no second thread");
        assert_eq!(again[0].id, listed[0].id);
        assert_eq!(again[0].title, listed[0].title);
        assert_eq!(again[0].created_at, listed[0].created_at);
    }

    #[test]
    fn threads_are_separate_folders_and_the_newest_activity_comes_first() {
        let dir = bot();
        let first = create(dir.path()).expect("first");
        let second = create(dir.path()).expect("second");
        assert_ne!(first.id, second.id);
        assert_ne!(
            super::dir(dir.path(), &first.id).expect("dir"),
            super::dir(dir.path(), &second.id).expect("dir")
        );

        // The conversation file's time is what orders them.
        let touched = super::dir(dir.path(), &first.id)
            .expect("dir")
            .join(bot_conversation::LEGACY_CONVERSATION_FILE);
        fs::write(&touched, "[]").expect("write");
        let file = fs::File::options()
            .write(true)
            .open(&touched)
            .expect("open");
        file.set_modified(SystemTime::now() + std::time::Duration::from_secs(60))
            .expect("later");

        assert_eq!(list(dir.path()).expect("list")[0].id, first.id);
        assert_eq!(latest(dir.path()).expect("latest"), first.id);
    }

    #[test]
    fn a_thread_is_titled_from_its_first_message_once_and_can_be_renamed() {
        let dir = bot();
        let thread = create(dir.path()).expect("thread");

        title_from_first_message(
            dir.path(),
            &thread.id,
            "\n  Revisa o PR   do botão de copiar, por favor, e me diz o que achou",
        );
        let titled = list(dir.path()).expect("list")[0].clone();
        assert_eq!(titled.title, "Revisa o PR do botão de copiar, por favo…");

        title_from_first_message(dir.path(), &thread.id, "outra coisa");
        assert_eq!(
            list(dir.path()).expect("list")[0].title,
            titled.title,
            "only the first message titles it"
        );

        assert_eq!(
            rename(dir.path(), &thread.id, "  Revisão  ")
                .expect("renamed")
                .title,
            "Revisão"
        );
        assert_eq!(
            rename(dir.path(), &thread.id, "").expect("cleared").title,
            ""
        );
        assert!(matches!(
            rename(dir.path(), &thread.id, &"x".repeat(61)),
            Err(BotError::InvalidThreadTitle)
        ));
    }

    #[test]
    fn deleting_a_thread_leaves_the_others_and_an_id_cannot_reach_outside() {
        let dir = bot();
        let keep = create(dir.path()).expect("keep");
        let drop = create(dir.path()).expect("drop");

        delete(dir.path(), &drop.id).expect("deleted");

        let ids: Vec<String> = list(dir.path())
            .expect("list")
            .into_iter()
            .map(|thread| thread.id)
            .collect();
        assert_eq!(ids, [keep.id]);
        for bad in ["..", "../..", "", "nao-e-um-id", &"A".repeat(32)] {
            assert!(
                matches!(super::dir(dir.path(), bad), Err(BotError::UnknownThread)),
                "{bad:?}"
            );
            assert!(delete(dir.path(), bad).is_err());
        }
    }

    #[test]
    fn a_thread_with_an_unanswered_request_is_listed_before_it_is_opened() {
        let folder = tempfile::tempdir().expect("folder");
        let asked = create(folder.path()).expect("thread").id;
        create(folder.path()).expect("quiet thread");
        let request = serde_json::from_value(serde_json::json!({
            "kind": "project", "items": [], "state": "pending",
        }))
        .expect("request");
        bot_conversation::append(
            &dir(folder.path(), &asked).expect("dir"),
            &[bot_conversation::ChatMessage::new(Author::Bot, "May I?").requesting(request)],
        )
        .expect("append");

        assert_eq!(
            pending_threads(folder.path(), "ada"),
            [key_of("ada", &asked)]
        );
    }

    #[test]
    fn the_main_thread_stays_when_another_is_more_recent() {
        let bot = tempfile::tempdir().expect("bot");
        let thread = |id: &str| ThreadSummary {
            id: id.to_owned(),
            title: String::new(),
            created_at: secs(1),
            updated_at: secs(1),
            main: false,
        };
        let main = |ids: &[&str]| {
            let mut threads: Vec<_> = ids.iter().map(|id| thread(id)).collect();
            mark_main(bot.path(), &mut threads);
            threads.into_iter().find(|one| one.main).map(|one| one.id)
        };
        assert_eq!(main(&["auto-x", "b", "a"]).as_deref(), Some("b"));
        assert_eq!(main(&["a", "b"]).as_deref(), Some("b"));
        // Deleted, so the latest takes its place.
        assert_eq!(main(&["a"]).as_deref(), Some("a"));
    }

    #[test]
    fn a_conversation_is_never_recalled_in_another_one() {
        // Only topics are recalled: the messages of other chats never reach this one.
        let dir = tempfile::tempdir().expect("dir");
        crate::bots::bot_topics::append(
            dir.path(),
            "aniversario",
            None,
            None,
            "Meu aniversário é em março",
            "2026-10-27",
        )
        .expect("topic");
        let old = create(dir.path()).expect("old");
        bot_conversation::append(
            &super::dir(dir.path(), &old.id).expect("dir"),
            &[crate::bots::bot_conversation::ChatMessage::new(
                Author::User,
                "Meu aniversário é em junho",
            )],
        )
        .expect("write");

        let found = crate::bots::bot_recall::recall(dir.path(), "Quando é meu aniversário mesmo?")
            .expect("recalled");

        assert!(!found.contains("junho"), "{found}");
        assert!(found.contains("março"), "{found}");
    }
}
