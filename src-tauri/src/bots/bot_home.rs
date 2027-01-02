//! The window's side of a bot's Files view; the documents and their rules are in the core.

use std::io;
use std::sync::Arc;

pub use lynx_core::bots::bot_home::*;
use tauri::{AppHandle, State};

use super::bot_chat::BotChat;
use super::bot_conversation::{self, Author};
use super::bot_folder::{self, BotsRoot};
use super::bot_thread;
use super::host_bots;
use lynx_server::bot_rpc::ManageRequest;

use BotHomeFailureKind as Kind;

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, BotHomeFailure> + Send + 'static,
) -> Result<T, BotHomeFailure> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|_| error(Kind::Other))?
}

#[tauri::command]
#[specta::specta]
pub async fn bots_home_list(
    app: AppHandle,
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<BotHomeIndex, BotHomeFailure> {
    let root = Arc::clone(root.inner());
    blocking(move || match host_bots::split(&id) {
        Some((bot, host)) => host_bots::home(&app, host, bot, ManageRequest::HomeList),
        None => list(&root.0, &id),
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_home_read(
    app: AppHandle,
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    file: BotHomeFile,
) -> Result<BotHomeDocument, BotHomeFailure> {
    let root = Arc::clone(root.inner());
    blocking(move || match host_bots::split(&id) {
        Some((bot, host)) => host_bots::home(&app, host, bot, ManageRequest::HomeRead { file }),
        None => read(&root.0, &id, &file),
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_home_save(
    app: AppHandle,
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    file: BotHomeFile,
    expected: String,
    text: String,
) -> Result<BotHomeDocument, BotHomeFailure> {
    let root = Arc::clone(root.inner());
    blocking(move || match host_bots::split(&id) {
        Some((bot, host)) => host_bots::home(
            &app,
            host,
            bot,
            ManageRequest::HomeSave {
                file,
                expected,
                text,
            },
        ),
        None => write(&root.0, &id, &file, &expected, text),
    })
    .await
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
        let home = home(&root.0, &id)?;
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

    #[test]
    fn desktop_ipc_exports_the_exact_finished_reply_and_refuses_protected_history() {
        use serde_json::{Value, json};
        use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
        use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets};
        use tauri::{WebviewUrl, WebviewWindowBuilder};

        use super::super::bot_conversation::ChatMessage;
        use super::super::claude_cli::ClaudeCli;
        use super::super::confidential_ledger::{self, Ledger};

        let temp = tempfile::tempdir().expect("temp");
        let root = BotsRoot(temp.path().join("bots"));
        fs::create_dir_all(root.0.join("test")).expect("bot");
        fs::write(root.0.join("test").join("bot.json"), "{}").expect("bot marker");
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
        let root_dir = root.0.clone();
        let provider = ClaudeCli::new(root.0.clone(), temp.path().to_path_buf());
        let chat = Arc::new(BotChat::new(root.0.clone(), Arc::new(provider)));
        let app = mock_builder()
            .manage(Arc::new(root))
            .manage(chat)
            .invoke_handler(tauri::generate_handler![bots_home_save_reply])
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
        let report = BotHomeFile::Report {
            name: "release-check".into(),
            version: 1,
        };
        let loaded = read(&root_dir, "test", &report).expect("report text");
        assert_eq!(loaded.text, reply.text);

        let mut ledger = Ledger::default();
        ledger.mark(&reply.id);
        confidential_ledger::write(&conversation, &ledger).expect("protect reply");
        let refusal = publish(&reply.id, "protected").expect_err("protected");
        assert_eq!(refusal["kind"], "confidential");
        let index = list(&root_dir, "test").expect("list");
        assert_eq!(index.reports.len(), 1);
    }
}
