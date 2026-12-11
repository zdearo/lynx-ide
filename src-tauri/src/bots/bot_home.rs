//! The bot's visible files are documents, not an explorer rooted at an arbitrary path. Credentials,
//! settings, databases, thread files, and hidden tool state have no representable file selector.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use specta::Type;
use tauri::State;

use super::bot_artifact;
use super::bot_chat::BotChat;
use super::bot_conversation::{self, Author};
use super::bot_folder::{self, BotsRoot, INSTRUCTIONS_FILE, INSTRUCTIONS_WRITING};
use super::bot_home_fs::Directory;
use super::bot_memory;
use super::bot_thread;
use super::bot_topics;

const MEMORY: &str = "MEMORY.md";
const MAX_INSTRUCTIONS_BYTES: usize = 32_000;
const SCAN_CAP: usize = 1024;
const LIST_CAP: usize = 200;
static REPORT_WRITING: Mutex<()> = Mutex::new(());

#[derive(Debug, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BotHomeFile {
    Instructions,
    Memory,
    Topic { name: String },
    Report { name: String, version: u32 },
}

#[derive(Debug, Serialize, Type)]
pub struct BotHomeTopic {
    pub name: String,
    pub title: String,
}

#[derive(Debug, Serialize, Type)]
pub struct BotHomeReport {
    pub name: String,
    pub versions: Vec<u32>,
}

#[derive(Debug, Serialize, Type)]
pub struct BotHomeIndex {
    pub topics: Vec<BotHomeTopic>,
    pub reports: Vec<BotHomeReport>,
}

#[derive(Debug, Serialize, Type)]
pub struct BotHomeDocument {
    pub text: String,
    pub revision: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum BotHomeFailureKind {
    UnknownBot,
    Conflict,
    NotFound,
    TooLarge,
    InvalidName,
    InvalidRequest,
    Confidential,
    Stopped,
    Other,
}
use BotHomeFailureKind as Kind;

#[derive(Debug, Serialize, Type)]
pub struct BotHomeFailure {
    pub kind: BotHomeFailureKind,
}

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, BotHomeFailure> + Send + 'static,
) -> Result<T, BotHomeFailure> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|_| error(Kind::Other))?
}

fn home(root: &BotsRoot, id: &str) -> Result<Directory, BotHomeFailure> {
    if !bot_folder::valid_id(id) {
        return Err(error(Kind::UnknownBot));
    }
    let home = Directory::open(&root.0)
        .and_then(|root| root.child(id))
        .map_err(problem)?;
    // Check the bot marker with the same file protections but do not read its contents.
    home.regular_file("bot.json").map_err(problem)?;
    Ok(home)
}

fn error(kind: Kind) -> BotHomeFailure {
    BotHomeFailure { kind }
}

fn problem(io: io::Error) -> BotHomeFailure {
    error(match io.kind() {
        io::ErrorKind::NotFound => Kind::NotFound,
        io::ErrorKind::AlreadyExists => Kind::Conflict,
        io::ErrorKind::FileTooLarge => Kind::TooLarge,
        _ => Kind::Other,
    })
}

fn version_name(version: u32) -> String {
    format!("{version:06}.md")
}

fn optional_dir(parent: &Directory, name: &str) -> Option<Directory> {
    parent.child(name).ok()
}

fn index(home: &Directory) -> Result<BotHomeIndex, BotHomeFailure> {
    let mut topics = Vec::new();
    if let Some(memory) = optional_dir(home, "memory") {
        for entry in memory.entries(SCAN_CAP).map_err(problem)? {
            let Some((filename, name)) = entry.to_str().and_then(|file| {
                file.strip_suffix(".md")
                    .filter(|name| bot_topics::valid_name(name))
                    .map(|name| (file, name))
            }) else {
                continue;
            };
            if let Ok(text) = memory.read_text(filename, bot_topics::MAX_TOPIC_BYTES) {
                let topic = bot_topics::topic_of(name, &text);
                topics.push(BotHomeTopic {
                    name: topic.name,
                    title: topic.title.chars().take(100).collect(),
                });
            }
        }
        topics.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        topics.truncate(LIST_CAP);
    }

    let mut reports = Vec::new();
    if let Some(artifacts) = optional_dir(home, "artifacts") {
        let mut remaining = SCAN_CAP * 4;
        for entry in artifacts.entries(SCAN_CAP).map_err(problem)? {
            let Some(name) = entry.to_str().filter(|name| bot_artifact::valid_name(name)) else {
                continue;
            };
            let Ok(directory) = artifacts
                .child(name)
                .and_then(|folder| folder.child("versions"))
            else {
                continue;
            };
            if remaining == 0 {
                break;
            }
            let entries = directory
                .entries(SCAN_CAP.min(remaining))
                .map_err(problem)?;
            remaining -= entries.len();
            let mut versions: Vec<u32> = entries
                .iter()
                .filter_map(|entry| entry.to_str())
                .filter_map(|file| {
                    let number: u32 = file.strip_suffix(".md")?.parse().ok()?;
                    (number > 0
                        && version_name(number) == file
                        && directory
                            .regular_file(file)
                            .is_ok_and(|(_, meta)| meta.len() <= bot_artifact::MAX_TEXT as u64))
                    .then_some(number)
                })
                .collect();
            versions.sort_unstable_by(|a, b| b.cmp(a));
            versions.truncate(LIST_CAP);
            if !versions.is_empty() {
                reports.push(BotHomeReport {
                    name: name.to_owned(),
                    versions,
                });
            }
        }
        reports.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        reports.truncate(LIST_CAP);
    }
    Ok(BotHomeIndex { topics, reports })
}

fn document(text: Option<String>) -> BotHomeDocument {
    let revision = text.as_ref().map_or_else(
        || "missing".to_owned(),
        |text| format!("{:x}", Sha256::digest(text.as_bytes())),
    );
    BotHomeDocument {
        text: text.unwrap_or_default(),
        revision,
    }
}

fn optional_text(
    dir: &Directory,
    name: &str,
    limit: usize,
) -> Result<Option<String>, BotHomeFailure> {
    match dir.read_text(name, limit) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(problem(error)),
    }
}

fn load(home: &Directory, file: &BotHomeFile) -> Result<BotHomeDocument, BotHomeFailure> {
    let text = match file {
        BotHomeFile::Instructions => Some(
            home.read_text(INSTRUCTIONS_FILE, MAX_INSTRUCTIONS_BYTES)
                .map_err(problem)?,
        ),
        BotHomeFile::Memory => optional_text(home, MEMORY, bot_memory::MAX_FILE_BYTES)?,
        BotHomeFile::Topic { name } if bot_topics::valid_name(name) => Some(
            home.child("memory")
                .and_then(|dir| dir.read_text(&format!("{name}.md"), bot_topics::MAX_TOPIC_BYTES))
                .map_err(problem)?,
        ),
        BotHomeFile::Report { name, version } if *version > 0 && bot_artifact::valid_name(name) => {
            Some(
                home.child("artifacts")
                    .and_then(|dir| dir.child(name))
                    .and_then(|dir| dir.child("versions"))
                    .and_then(|dir| dir.read_text(&version_name(*version), bot_artifact::MAX_TEXT))
                    .map_err(problem)?,
            )
        }
        _ => return Err(error(Kind::InvalidName)),
    };
    Ok(document(text))
}

fn save(
    home: &Directory,
    file: &BotHomeFile,
    expected: &str,
    text: String,
) -> Result<BotHomeDocument, BotHomeFailure> {
    let (lock, max) = match file {
        BotHomeFile::Instructions => (&INSTRUCTIONS_WRITING, MAX_INSTRUCTIONS_BYTES),
        BotHomeFile::Memory => (&bot_memory::WRITING, bot_memory::MAX_FILE_BYTES),
        BotHomeFile::Topic { name } if bot_topics::valid_name(name) => {
            (&bot_topics::WRITING, bot_topics::MAX_TOPIC_BYTES)
        }
        BotHomeFile::Report { .. } => return Err(error(Kind::InvalidRequest)),
        _ => return Err(error(Kind::InvalidName)),
    };
    if text.len() > max {
        return Err(error(Kind::TooLarge));
    }
    // Use the same locks as the ordinary bot/settings/CLI writers. The revision stays valid until
    // this update commits, even if a bot appends memory while the user is editing.
    let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
    if load(home, file)?.revision != expected {
        return Err(error(Kind::Conflict));
    }
    let saved = match file {
        BotHomeFile::Instructions => {
            bot_folder::check_instructions(&text).map_err(|_| error(Kind::InvalidRequest))?;
            let cleaned = text.trim().to_owned();
            home.write_text(INSTRUCTIONS_FILE, &cleaned)
                .map_err(problem)?;
            cleaned
        }
        BotHomeFile::Memory => {
            home.write_text(MEMORY, &text).map_err(problem)?;
            text
        }
        BotHomeFile::Topic { name } => {
            let cleaned = bot_memory::redact(&text);
            home.child("memory")
                .and_then(|dir| dir.write_text(&format!("{name}.md"), &cleaned))
                .map_err(problem)?;
            cleaned
        }
        BotHomeFile::Report { .. } => return Err(error(Kind::InvalidRequest)),
    };
    Ok(document(Some(saved)))
}

fn publish_reply(home: &Directory, name: &str, markdown: &str) -> Result<(), BotHomeFailure> {
    if !bot_artifact::valid_name(name) {
        return Err(error(Kind::InvalidName));
    }
    if markdown.len() > bot_artifact::MAX_TEXT {
        return Err(error(Kind::TooLarge));
    }
    let _guard = REPORT_WRITING
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let versions = home
        .ensure_child("artifacts")
        .and_then(|dir| dir.ensure_child(name))
        .and_then(|dir| dir.ensure_child("versions"))
        .map_err(problem)?;
    if !versions.entries(1).map_err(problem)?.is_empty() {
        return Err(error(Kind::Conflict));
    }
    versions
        .write_new(&version_name(1), markdown)
        .map_err(problem)
}

#[tauri::command]
#[specta::specta]
pub async fn bots_home_list(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<BotHomeIndex, BotHomeFailure> {
    let root = Arc::clone(root.inner());
    blocking(move || index(&home(&root, &id)?)).await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_home_read(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    file: BotHomeFile,
) -> Result<BotHomeDocument, BotHomeFailure> {
    let root = Arc::clone(root.inner());
    blocking(move || load(&home(&root, &id)?, &file)).await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_home_save(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    file: BotHomeFile,
    expected: String,
    text: String,
) -> Result<BotHomeDocument, BotHomeFailure> {
    let root = Arc::clone(root.inner());
    blocking(move || save(&home(&root, &id)?, &file, &expected, text)).await
}

/// Saves one finished, non-confidential reply as a new published Markdown report. Never accepts
/// frontend-supplied Markdown: the chosen message has to exist in the exact direct thread.
#[tauri::command]
#[specta::specta]
pub async fn bots_home_save_reply(
    root: State<'_, Arc<BotsRoot>>,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    message: String,
    name: String,
) -> Result<(), BotHomeFailure> {
    let root = Arc::clone(root.inner());
    let chat = Arc::clone(chat.inner());
    blocking(move || {
        let home = home(&root, &id)?;
        let source = home
            .child("threads")
            .and_then(|threads| threads.child(&thread))
            .map_err(problem)?;
        source.regular_file("thread.json").map_err(problem)?;
        if let Err(error) = source.regular_file("conversation.sqlite3") {
            if error.kind() != io::ErrorKind::NotFound {
                return Err(problem(error));
            }
            source.regular_file("conversation.json").map_err(problem)?;
        }
        if let Err(err) = source.regular_file("confidential.json")
            && err.kind() != io::ErrorKind::NotFound
        {
            return Err(error(Kind::Confidential));
        }
        if chat
            .thread_is_confidential(&id, &thread)
            .map_err(|_| error(Kind::Confidential))?
        {
            return Err(error(Kind::Confidential));
        }
        let folder = bot_folder::folder_of(&root.0, &id).map_err(|_| error(Kind::UnknownBot))?;
        let conversation = bot_thread::dir(&folder, &thread).map_err(|_| error(Kind::NotFound))?;
        let page = bot_conversation::page_around(&conversation, &message, 1)
            .map_err(|_| error(Kind::NotFound))?;
        let reply = page
            .messages
            .iter()
            .find(|reply| reply.id == message)
            .ok_or_else(|| error(Kind::NotFound))?;
        if reply.author != Author::Bot || reply.request.is_some() || reply.text.trim().is_empty() {
            return Err(error(Kind::InvalidRequest));
        }
        if reply.stopped {
            return Err(error(Kind::Stopped));
        }
        publish_reply(&home, &name, &reply.text)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[cfg(unix)]
    use std::path::Path;

    fn fixture() -> (tempfile::TempDir, BotsRoot, Directory) {
        let temp = tempfile::tempdir().expect("temp");
        let root = BotsRoot(temp.path().join("bots"));
        fs::create_dir_all(root.0.join("test").join("memory")).expect("bot");
        fs::write(root.0.join("test").join("bot.json"), "{}").expect("bot marker");
        fs::write(
            root.0.join("test").join(INSTRUCTIONS_FILE),
            "Default instructions",
        )
        .expect("instructions");
        let opened = home(&root, "test").expect("open");
        (temp, root, opened)
    }

    #[test]
    fn instructions_and_memory_are_revision_checked_against_the_same_native_files() {
        let (_temp, root, opened) = fixture();
        let instructions = load(&opened, &BotHomeFile::Instructions).expect("read");
        let saved = save(
            &opened,
            &BotHomeFile::Instructions,
            &instructions.revision,
            "  Revised directions ".into(),
        )
        .expect("save");
        assert_eq!(saved.text, "Revised directions");
        assert_eq!(
            fs::read_to_string(root.0.join("test").join(INSTRUCTIONS_FILE)).expect("disk"),
            saved.text
        );
        let refusal = save(
            &opened,
            &BotHomeFile::Instructions,
            &instructions.revision,
            "Old draft".into(),
        )
        .expect_err("conflict");
        assert!(matches!(refusal.kind, Kind::Conflict));

        let empty = load(&opened, &BotHomeFile::Memory).expect("missing memory");
        assert!(empty.text.is_empty());
        bot_memory::save(&root.0.join("test"), "Bot memory changed").expect("legacy operation");
        let refusal = save(
            &opened,
            &BotHomeFile::Memory,
            &empty.revision,
            "A second change".into(),
        )
        .expect_err("conflict");
        assert!(matches!(refusal.kind, Kind::Conflict));
        assert_eq!(
            load(&opened, &BotHomeFile::Memory).expect("read").text,
            "Bot memory changed"
        );
    }

    #[test]
    fn the_index_uses_existing_topics_and_only_exposes_published_reports() {
        let (_temp, root, opened) = fixture();
        let path = root.0.join("test");
        fs::write(
            path.join("memory").join("release.md"),
            "---\ntitle: Release notes\n---\nTest",
        )
        .expect("topic");
        fs::write(path.join("memory").join("archive.md"), "hidden archive").expect("archive");
        fs::write(path.join("mcp.json"), "do not show").expect("secret");
        fs::create_dir(path.join("internal")).expect("state");
        publish_reply(&opened, "release-checks", "# Pass\n\nAll checks passed.").expect("report");
        let second = publish_reply(&opened, "release-checks", "Replacement").expect_err("exists");
        assert!(matches!(second.kind, Kind::Conflict));
        let docs = index(&opened).expect("list");
        assert_eq!(docs.topics.len(), 1);
        assert_eq!(docs.topics[0].title, "Release notes");
        assert_eq!(docs.reports[0].name, "release-checks");
        assert_eq!(docs.reports[0].versions, vec![1]);

        let topic = BotHomeFile::Topic {
            name: "release".into(),
        };
        let before = load(&opened, &topic).expect("read");
        save(&opened, &topic, &before.revision, "Revised topic".into()).expect("edit");
        assert_eq!(
            bot_topics::read(&path, "release").expect("provider sees edit"),
            "Revised topic"
        );
        let report = BotHomeFile::Report {
            name: "release-checks".into(),
            version: 1,
        };
        let original = load(&opened, &report).expect("markdown report");
        assert_eq!(original.text, "# Pass\n\nAll checks passed.");
        assert!(matches!(
            save(&opened, &report, &original.revision, "Rewrite".into())
                .expect_err("readonly")
                .kind,
            Kind::InvalidRequest
        ));
        assert!(
            load(
                &opened,
                &BotHomeFile::Topic {
                    name: "../mcp".into()
                }
            )
            .is_err()
        );
        assert!(
            load(
                &opened,
                &BotHomeFile::Topic {
                    name: "archive".into()
                }
            )
            .is_err()
        );
        assert!(
            load(
                &opened,
                &BotHomeFile::Report {
                    name: "../internal".into(),
                    version: 1
                }
            )
            .is_err()
        );
        assert!(home(&root, "../test").is_err());
    }

    #[test]
    fn desktop_ipc_exports_the_exact_finished_reply_and_refuses_protected_history() {
        use serde_json::{Value, json};
        use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
        use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets};
        use tauri::{WebviewUrl, WebviewWindowBuilder};

        use super::super::bot_conversation::ChatMessage;
        use super::super::claude_cli::ClaudeCli;
        use super::super::confidential_ledger::{self, Ledger};

        let (temp, root, _opened) = fixture();
        let bot = root.0.join("test");
        let thread = bot_thread::create(&bot).expect("create direct thread");
        let conversation = bot_thread::dir(&bot, &thread.id).expect("thread");
        let reply = ChatMessage::new(Author::Bot, "# Release check\nClean working tree.");
        let user = ChatMessage::new(Author::User, "Run the release checks");
        let stopped = ChatMessage::new(Author::Bot, "Partial report").stopped();
        bot_conversation::append(
            &conversation,
            &[user.clone(), reply.clone(), stopped.clone()],
        )
        .expect("store real history");
        let provider = ClaudeCli::new(root.0.clone(), temp.path().to_path_buf());
        let chat = Arc::new(BotChat::new(root.0.clone(), Arc::new(provider)));
        let app = mock_builder()
            .manage(Arc::new(root))
            .manage(chat)
            .invoke_handler(tauri::generate_handler![
                bots_home_read,
                bots_home_save,
                bots_home_list,
                bots_home_save_reply
            ])
            .build(mock_context(noop_assets()))
            .expect("app");
        let window = WebviewWindowBuilder::new(&app, "main", WebviewUrl::default())
            .build()
            .expect("window");
        let invoke = |cmd: &str, args| {
            get_ipc_response(
                &window,
                tauri::webview::InvokeRequest {
                    cmd: cmd.into(),
                    callback: CallbackFn(0),
                    error: CallbackFn(1),
                    url: window.url().expect("local app URL"),
                    body: InvokeBody::Json(args),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.into(),
                },
            )
            .map(|response| match response {
                InvokeResponseBody::Json(response) => {
                    serde_json::from_str::<Value>(&response).expect("JSON response")
                }
                _ => panic!("expected JSON"),
            })
        };
        let publish = |message: &str, name: &str| {
            invoke(
                "bots_home_save_reply",
                json!({
                    "id": "test", "thread": thread.id, "message": message, "name": name
                }),
            )
        };
        assert!(publish(&user.id, "user-message").is_err());
        assert!(publish(&stopped.id, "partial").is_err());
        publish(&reply.id, "release-check").expect("publish finished reply");
        assert!(publish(&reply.id, "release-check").is_err());
        let loaded = invoke(
            "bots_home_read",
            json!({
                "id": "test", "file": {"kind": "report", "name": "release-check", "version": 1}
            }),
        )
        .expect("report text");
        assert_eq!(loaded["text"], reply.text);
        assert!(
            invoke(
                "bots_home_read",
                json!({
                    "id": "test", "file": {"kind": "credential", "name": "mcp.json"}
                })
            )
            .is_err()
        );

        let mut ledger = Ledger::default();
        ledger.mark(&reply.id);
        confidential_ledger::write(&conversation, &ledger).expect("protect reply");
        let refusal = publish(&reply.id, "protected").expect_err("protected");
        assert_eq!(refusal["kind"], "confidential");
        let index = invoke("bots_home_list", json!({"id": "test"})).expect("list");
        assert_eq!(index["reports"].as_array().expect("reports").len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_hardlinks_and_nonregular_files_never_become_documents() {
        use std::os::unix::fs::symlink;
        let (temp, root, opened) = fixture();
        let secret = temp.path().join("secret.md");
        fs::write(&secret, "private").expect("secret fixture");
        let path = root.0.join("test");
        symlink(&secret, path.join(MEMORY)).expect("symlink");
        fs::hard_link(&secret, path.join("memory").join("fake.md")).expect("hardlink");
        fs::create_dir(path.join("memory").join("dir.md")).expect("directory");
        symlink(Path::new(&secret), path.join("memory").join("redirect.md")).expect("topic link");
        let redirected = BotHomeFile::Topic {
            name: "redirect".into(),
        };
        assert!(load(&opened, &BotHomeFile::Memory).is_err());
        assert!(load(&opened, &redirected).is_err());
        assert!(save(&opened, &redirected, "missing", "should not write".into()).is_err());
        assert!(index(&opened).expect("scan").topics.is_empty());
        symlink(&path, root.0.join("linked-bot")).expect("redirected bot");
        assert!(home(&root, "linked-bot").is_err());
        symlink(temp.path(), path.join("artifacts")).expect("report link");
        assert!(publish_reply(&opened, "redirect", "should not write").is_err());
        assert_eq!(
            fs::read_to_string(secret).expect("secret unchanged"),
            "private"
        );
    }
}
