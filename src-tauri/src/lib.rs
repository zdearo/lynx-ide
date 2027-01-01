mod agents;
mod app_info;
mod app_log;
mod bots;
mod browser;
mod changes;
mod chat;
mod config;
#[cfg(debug_assertions)]
mod dev_scope;
mod emulator;
mod error;
mod files;
use lynx_core::git;
mod ipc;
mod links;
mod orchestration;
mod performance;
mod persistence;
use lynx_core::private_file;
mod process;
mod pull_request;
mod remote;
mod team;
mod terminal;
use lynx_core::unix_secs;
mod updates;
mod usage;
mod watching;
pub mod windows;
mod workspace;

use lynx_pty_daemon::server::daemon_dir;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tauri::{Manager, RunEvent};

use agents::hook_hub::HookHub;
use agents::hook_targets::HookTargets;
use config::ConfigStore;
use config::config_events::start_config_watcher;
use persistence::AppDatabase;
use process::app_image_environment;
use terminal::terminal_events::TauriEventSink;
use terminal::terminal_manager::TerminalManager;
use usage::plan_usage_service::PlanUsageService;
use usage::{claude_usage, codex_usage};
use watching::watch_commands::WatchState;
use workspace::workspace_service::WorkspaceService;

/// `LYNX_HOME` wins, so tests and portable setups can keep everything in one folder.
#[cfg(not(debug_assertions))]
fn lynx_home(user_home: PathBuf) -> PathBuf {
    std::env::var_os("LYNX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home.join(".lynx"))
}

/// A debug build keeps to its branch's own folder unless `LYNX_HOME` says otherwise.
#[cfg(debug_assertions)]
fn lynx_home(user_home: PathBuf) -> PathBuf {
    match std::env::var_os("LYNX_HOME") {
        Some(home) => PathBuf::from(home),
        None => dev_scope::dev_home(dev_scope_branch(), &user_home),
    }
}

/// The branch of this debug build, read once: every call must agree, or the data would split.
#[cfg(debug_assertions)]
fn dev_scope_branch() -> &'static str {
    static BRANCH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BRANCH.get_or_init(|| {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        dev_scope::dev_branch(manifest.parent().unwrap_or(manifest))
    })
}

#[cfg(not(debug_assertions))]
fn app_database_file(app_data: PathBuf) -> PathBuf {
    app_data.join("app.db")
}

#[cfg(debug_assertions)]
fn app_database_file(app_data: PathBuf) -> PathBuf {
    dev_scope::dev_database(&app_data, dev_scope_branch())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // The harness runs this same binary for each hook event; it answers and exits without a window.
    if let Some(code) = agents::codex_app_server::run_if_requested() {
        std::process::exit(code);
    }
    let arguments: Vec<String> = std::env::args().collect();
    #[cfg(target_os = "linux")]
    if let Some(code) = bots::trigger_headless::run_if_requested(&arguments) {
        std::process::exit(code);
    }
    if let Some(code) = agents::hook_relay::run_if_requested(&arguments)
        .or_else(|| agents::tool_cli::run_if_requested(&arguments))
        .or_else(|| {
            bots::bot_cli::run_if_requested(&arguments, || {
                let home = std::env::var_os("LYNX_HOME")
                    .map(PathBuf::from)
                    .or_else(|| std::env::home_dir().map(lynx_home))?;
                Some(home.join("bots"))
            })
        })
        .or_else(|| {
            config::config_cli::run_if_requested(&arguments, || std::env::home_dir().map(lynx_home))
        })
        .or_else(|| terminal::daemon_host::run_if_requested(&arguments))
        .or_else(|| {
            let folder = daemon_dir(&lynx_home(std::env::home_dir()?));
            terminal::daemon_host::start_outside_if_requested(
                &arguments,
                &folder,
                std::env::current_exe().ok(),
            )
        })
    {
        std::process::exit(code);
    }

    #[cfg(target_os = "linux")]
    if lynx_home(std::env::home_dir().unwrap_or_default())
        .join("headless-profile.json")
        .exists()
    {
        eprintln!("An enrolled host profile must run with --bot-host, not the desktop.");
        return;
    }

    let builder = ipc::builder();

    let application = tauri::Builder::default();
    // One Lynx at a time: a second one would take the hub's address file from the first. The
    // plugin goes first, as it must. A debug build is left out so `tauri dev` runs beside the
    // installed app.
    #[cfg(all(desktop, not(debug_assertions)))]
    let application = application.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        windows::focus_existing(app);
    }));
    application
        .on_window_event(|window, event| {
            browser::on_window_event(window, event);
            windows::on_window_event(window, event);
        })
        .manage(performance::PerformanceCapture::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app);

            // Desktop only. Checks run from Rust, so the webview gets no updater permission.
            #[cfg(desktop)]
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;

            let user_home = app.path().home_dir()?;
            let remote_profile = lynx_home(user_home.clone());
            // The log starts first, so what follows is recorded. Without it the app still runs.
            if let Err(error) = app_log::init(&lynx_home(user_home.clone())) {
                eprintln!("lynx: could not start the log: {error}");
            }
            #[cfg(debug_assertions)]
            log::info!(
                "debug build on branch \"{}\": LYNX_HOME {}",
                dev_scope_branch(),
                lynx_home(user_home.clone()).display()
            );
            let executable = app_image_environment::launch_executable(std::env::current_exe().ok());
            // A debug build keeps its agents' settings in its own folder, so it never rewrites the installed
            // app's hooks or MCP entry in the person's home.
            #[cfg(debug_assertions)]
            let agents_home = lynx_home(user_home.clone());
            #[cfg(not(debug_assertions))]
            let agents_home = user_home.clone();
            let hook_targets = HookTargets::from_environment(
                &agents_home,
                &lynx_home(user_home.clone()),
                executable.as_deref(),
            );
            // Agents turned on before the browser tools existed get them too; this waits on the
            // agents' CLIs, so it stays off the startup path.
            let pending_tools = hook_targets.clone();
            let _ = std::thread::Builder::new()
                .name("browser-tools-install".to_owned())
                .spawn(move || pending_tools.refresh_agent_tools());
            app.manage(hook_targets);

            let config = Arc::new(ConfigStore::open(
                lynx_home(user_home.clone()).join("config.json"),
                user_home,
            ));
            start_config_watcher(Arc::clone(&config), app.handle().clone());
            app.manage(Arc::clone(&config));

            let updates = Arc::new(updates::update_service::UpdateService::new(
                app.handle().clone(),
            ));
            Arc::clone(&updates).start_schedule(Arc::clone(&config));
            app.manage(updates);

            app.manage(Arc::new(chat::worker_runs::WorkerRuns::default()));
            app.manage(Arc::new(chat::chat_queue::ChatQueue::default()));
            let remote_records = app.handle().clone();
            app.manage(Arc::new(chat::remote_chats::RemoteChats::new(Arc::new(
                move |session: &str, record| {
                    chat::chat_commands::relay_remote(&remote_records, session, record)
                },
            ))));
            let chat_events = app.handle().clone();
            app.manage(Arc::new(chat::chat_sessions::ChatSessions::new(
                lynx_home(app.path().home_dir()?),
                move |session, event| {
                    let ended = matches!(event, lynx_core::chat::ChatEvent::TurnEnded { .. });
                    chat::chat_commands::relay(&chat_events, session, event);
                    // A finished turn of a bot may leave something to remember.
                    if ended
                        && let Ok(bots::conversation_key::SessionKey::Thread { bot, thread }) =
                            session.parse()
                    {
                        let chat = chat_events.state::<Arc<bots::bot_chat::BotChat>>();
                        bots::bot_chat::BotChat::after_turn(Arc::clone(&chat), bot, thread);
                    }
                },
            )));

            // The chat core runs the conversations of the bots.
            let bots = app.handle().clone();
            app.state::<Arc<chat::chat_sessions::ChatSessions>>()
                .register_profiles(move |session| {
                    let key = session.parse::<bots::conversation_key::SessionKey>().ok()?;
                    if !bots.state::<Arc<bots::bot_chat::BotChat>>().in_core(&key) {
                        return Some(Err("this bot conversation is not run here".to_owned()));
                    }
                    let cli = bots.state::<Arc<bots::claude_cli::ClaudeCli>>();
                    Some(cli.launch(&key).map_err(|error| error.to_string()))
                });
            let idle = app.handle().clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(60));
                    // A quiet conversation gives back its process; the next message resumes it.
                    idle.state::<Arc<chat::chat_sessions::ChatSessions>>()
                        .end_idle(Duration::from_secs(30 * 60));
                }
            });

            // Every bot has its own folder under Lynx's data. Each bot's Claude runs from there, and
            // the user's home is kept out of its memory.
            let bots_dir = lynx_home(app.path().home_dir()?).join("bots");
            let bots_root = Arc::new(bots::bot_folder::BotsRoot(bots_dir.clone()));
            app.manage(Arc::clone(&bots_root));
            app.manage(Arc::new(bots::host_bots::HostBots::new(
                bots_dir.with_file_name("remote-bots.json"),
            )));
            app.manage(Arc::new(bots::host_projects::HostGrants::new(
                bots_dir.with_file_name("host-grants.json"),
            )));
            app.manage(Arc::new(bots::host_bridge::HostBridge::new(
                bots_dir.with_file_name("host-bridge.json"),
            )));
            app.manage(Arc::new(bots::host_channels::HostChannels::new(
                bots_dir.with_file_name("remote-channels.json"),
            )));
            let bot_connections = Arc::new(bots::bot_connections::BotConnections::new(
                bots_dir.with_file_name("bot-connections.json"),
            ));
            let bot_catalog = Arc::new(bots::bot_catalog::BotCatalog::new(bots_dir.clone()));
            bot_connections.set_catalog(bot_catalog.clone());
            let changed_connections = app.handle().clone();
            bot_connections.on_changed(Arc::new(move |bot| {
                let _ = bots::bots_events::BotConnectionsChanged {
                    bot: bot.to_owned(),
                }
                .emit(&changed_connections);
            }));
            let bot_triggers = Arc::new(bots::bot_triggers::BotTriggers::new(
                bots_dir.clone(),
                Arc::clone(&bot_connections),
            ));
            bot_triggers.set_skills(Arc::new(bots::bot_triggers::FolderSkills));
            app.manage(Arc::clone(&bot_triggers));
            app.manage(bot_connections);
            let claude_cli = Arc::new(bots::claude_cli::ClaudeCli::new(
                bots_dir.clone(),
                app.path().home_dir()?,
            ));
            app.manage(Arc::clone(&claude_cli));
            let bot_chat = Arc::new(bots::bot_chat::BotChat::new(
                bots_dir.clone(),
                Arc::clone(&claude_cli),
            ));
            // Turns the app stopped writing are marked interrupted here, before any message can be sent.
            bot_chat.recover();
            // The screen hears a bot's turn changes and the pieces of its wake replies from here on.
            bots::bot_turn_ipc::connect(app.handle(), &bot_chat);
            // Read per turn, so the switch in the settings applies without a restart.
            let capture_config = Arc::clone(&config);
            bot_chat.attach_capture(Arc::new(move || {
                capture_config.config().bots.memory.capture
            }));
            app.manage(bot_chat);
            let channels_dir = lynx_home(app.path().home_dir()?).join("channels");
            let channel_chat = Arc::new(
                bots::channel_chat::ChannelChat::new(bots_dir.clone(), channels_dir, claude_cli)
                    .with_members(Arc::new(bots::host_bridge::AppMembers(
                        app.handle().clone(),
                    ))),
            );
            // Jev picks who answers when the user turned it on and saved a key; both are read per message.
            let decider_config = Arc::clone(&config);
            channel_chat.attach_decider(Arc::new(bots::jev_decider::JevDecider::new(
                bots_dir.join("jev.key"),
                Arc::new(move || decider_config.config().bots.decider.enabled),
            )));
            app.manage(channel_chat);
            app.manage(Arc::new(bots::channel_turns::ChannelRuns::default()));
            app.manage(Arc::new(bots::bot_private::PrivateMessages::new(
                bots_dir.clone(),
                lynx_home(app.path().home_dir()?).join("channels"),
            )));

            // AppDatabase::open creates the folder the file sits in.
            let database_file = app_database_file(app.path().app_data_dir()?);
            let worktrees_config = Arc::clone(&config);
            let workspace = WorkspaceService::new(
                AppDatabase::open(&database_file)?,
                Arc::new(move || worktrees_config.worktrees_directory()),
            );
            let windows_database = workspace.database();
            app.manage(Arc::new(remote::RemoteState::new(
                remote_profile,
                workspace.database(),
                app.path().resource_dir()?,
            )));
            app.manage(workspace);

            app.manage(WatchState::default());
            app.manage(PlanUsageService::new(
                codex_usage::installed(),
                claude_usage::installed(),
            ));

            let browser_home = lynx_home(app.path().home_dir()?);
            app.manage(Arc::new(chat::chat_history::ChatHistory::new(
                persistence::Database::open(&database_file)?,
            )));
            chat::chat_commands::resume_remote(app.handle());
            let browser_database = Arc::new(AppDatabase::open(&database_file)?);
            let browser_service = Arc::new(
                browser::BrowserService::new(
                    browser_home,
                    Arc::new(browser::TauriBrowserEvents::new(app.handle().clone())),
                    browser::frame_sink(app.handle().clone()),
                )
                .with_registry_database(browser_database)?,
            );
            let (hosted_app, hosted_catalog) = (app.handle().clone(), Arc::clone(&bot_catalog));
            browser_service.set_host_connectors(Box::new(move |host, tool| {
                bots::bot_tools::host_connector(&hosted_app, &hosted_catalog, host, tool)
            }));
            browser_service.set_remote_engines(Arc::clone(
                app.state::<Arc<remote::RemoteState>>().inner(),
            ) as Arc<_>);
            let hosts_browser = Arc::downgrade(&browser_service);
            app.state::<Arc<remote::RemoteState>>()
                .on_endpoint(Box::new(move |host, endpoint| {
                    let Some(browser) = hosts_browser.upgrade() else {
                        return;
                    };
                    // Fails only while the app is closing.
                    let _ = browser.attach_host(host.id.clone(), host.alias.clone(), endpoint);
                }));
            let browser_for_events = Arc::clone(&browser_service);
            app.manage(Arc::clone(&browser_service));

            let emulator_service = Arc::new(emulator::EmulatorService::new());
            app.manage(Arc::clone(&emulator_service));

            // The manager records each session's owner; the browser tools read it.
            let owners = browser::SessionOwners::default();
            app.manage(owners.clone());

            // Agents reach the browser through the same listener their hooks use.
            let hub_home = lynx_home(app.path().home_dir()?);
            let hook_hub = HookHub::start(&hub_home);
            app.manage(hook_hub.clone());
            // Windows only, until named pipes: its port changes with each run, so the address goes to a file.
            // A debug build keeps to its own variables unless it has a home of its own, so a
            // `tauri dev` next to the installed app does not take the file over from it.
            #[cfg(windows)]
            {
                if !cfg!(debug_assertions) || std::env::var_os("LYNX_HOME").is_some() {
                    // Without the file, agents fall back to the variables they started with.
                    let _ = hook_hub.publish_address(&hub_home.join("hub.json"));
                }
            }
            // A bot's Claude reaches the app through the hub, started from this executable. The registered
            // repositories are what it may ask to read.
            let registered: Arc<dyn bots::bot_access::RegisteredRepos> = Arc::new(
                workspace::registered_repos::RegisteredWorkspaces(app.handle().clone()),
            );
            app.state::<Arc<bots::bot_chat::BotChat>>()
                .open_all_projects(Arc::clone(&registered));
            app.manage(Arc::clone(&registered));
            // Decides a bot's calls to its protected MCP servers. The hub answers it and the bridge registers each turn.
            let mcp_gate = Arc::new(bots::mcp_gate::McpGate::default());
            // Tool approvals remain independent of historical conversation privacy.
            let approval_rules = Arc::new(bots::mcp_policy_store::McpPolicyStore::new(
                lynx_home(app.path().home_dir()?).join(bots::mcp_policy_store::FILE_NAME),
            ));
            app.state::<Arc<bots::claude_cli::ClaudeCli>>()
                .attach_policy(Arc::clone(&approval_rules));
            app.manage(approval_rules);
            // The screens that answer a held call reach the gate through the app's state.
            app.manage(Arc::clone(&mcp_gate));
            bots::mcp_commands::connect(app.handle(), &mcp_gate);
            if let Some(executable) =
                app_image_environment::launch_executable(std::env::current_exe().ok())
            {
                app.state::<Arc<bots::claude_cli::ClaudeCli>>().attach(
                    bots::bot_bridge::BotBridge::new(
                        hook_hub.clone(),
                        executable,
                        Arc::clone(&registered),
                        Arc::clone(&mcp_gate),
                    ),
                );
            }
            let terminal_database = Arc::new(AppDatabase::open(&database_file)?);
            // The team has its own connection to the same file.
            // A bot joins a team only while its folder is under the bots folder. One check is built here:
            // the service keeps a copy and the startup reconcile below reads the same bots folder.
            let team_database = Arc::new(AppDatabase::open(&database_file)?);
            let team_bots = bots_dir.clone();
            let host_grants = Arc::clone(&app.state::<Arc<bots::host_projects::HostGrants>>());
            let bot_exists = move |bot_id: &str| {
                bots::bot_folder::folder_of(&team_bots, bot_id).is_ok()
                    || bots::host_projects_app::is_member(&host_grants, bot_id)
            };
            let team = Arc::new(team::team_service::TeamService::new(
                team_database.shared(),
                Box::new(bot_exists.clone()),
            ));
            app.manage(Arc::clone(&team));
            // Orchestration works on the team's members. It reads terminals, worktrees and settings from the
            // managed services when a call needs them.
            let orchestration = Arc::new(orchestration::service::Orchestration::new(
                Arc::clone(&team),
                Arc::new(orchestration::host::AppWorkers::new(
                    app.handle().clone(),
                    Arc::clone(&config),
                )),
            ));
            app.manage(Arc::clone(&orchestration));
            // The reports a coordinator is handed come from the orchestration: its workers' reports wait in the team.
            let reports: Arc<dyn orchestration::reports::ReportSource> = orchestration.clone();
            // A bot deleted before its team lines went with it may have left members behind. Only a folder that is
            // really gone counts: an unreadable bot.json must not clear a bot's team. Best effort: a failure is
            // logged and the app still starts.
            // The check answers "does the bot still exist": the team keeps every bot whose folder is there.
            // A host's bot has no folder here.
            let bot_folder_exists =
                |bot_id: &str| bot_id.contains('@') || bots_dir.join(bot_id).is_dir();
            match team.remove_missing_bots(bot_folder_exists) {
                Ok(0) => {}
                Ok(removed) => {
                    log::info!("removed {removed} team members of bots that no longer exist")
                }
                Err(error) => log::error!("could not clear the team of deleted bots: {error}"),
            }
            bots::bots_commands::reconcile_project_teams(
                &bots_dir,
                registered.as_ref(),
                team.as_ref(),
            );
            let announce = bots::bots_commands::announce_message(app.handle().clone());
            let bot_chat = Arc::clone(&*app.state::<Arc<bots::bot_chat::BotChat>>());
            bot_chat.attach_announce(Arc::clone(&announce));
            bot_chat.attach_reports(Arc::clone(&reports));
            {
                let core = app.handle().clone();
                bot_chat.attach_core(Box::new(move |session, note| {
                    use bots::conversation_key::SessionKey;
                    let chat = core.state::<Arc<bots::bot_chat::BotChat>>();
                    let (bot, thread) = match session {
                        SessionKey::Thread { bot, thread } => (bot, thread.clone()),
                        SessionKey::Channel { bot, id } => {
                            if bots::channel_turns::report(&core, bot, id, note)? {
                                return Ok(());
                            }
                            // Out of that channel: the bot reads it in its own conversation.
                            let thread = chat.thread_for(session).map_err(|e| e.to_string())?;
                            (bot, thread)
                        }
                    };
                    let thread = thread.as_str();
                    let history = core.state::<Arc<chat::chat_history::ChatHistory>>();
                    // Before the note makes a row, which would leave the thread's past behind.
                    chat.import_thread(history.database(), bot, thread)
                        .map_err(|error| error.to_string())?;
                    let session = bots::bot_thread::key_of(bot, thread);
                    // A bot is autonomous: its turns and its workers ask for nothing.
                    chat::chat_commands::submit_report(
                        &core,
                        &session,
                        note,
                        lynx_core::chat::ChatMode::All,
                    )
                    .map_err(|error| error.to_string())
                }));
            }
            {
                let queue = Arc::clone(&*app.state::<Arc<chat::chat_queue::ChatQueue>>());
                bot_chat.attach_core_busy(Box::new(move |prefix| queue.answering(prefix)));
            }
            {
                let core = app.handle().clone();
                bot_chat.attach_core_said(Box::new(move |conversation| {
                    let history = core.state::<Arc<chat::chat_history::ChatHistory>>();
                    history.database().chat_said(conversation).ok()
                }));
            }
            {
                let core = app.handle().clone();
                bot_chat.attach_core_images(Box::new(move |session, name, image| {
                    chat::chat_commands::relay(
                        &core,
                        session,
                        lynx_core::chat::ChatEvent::Tool(lynx_core::chat::ToolActivity {
                            id: uuid::Uuid::new_v4().to_string(),
                            title: Some(name),
                            kind: Some("image".to_owned()),
                            status: Some("completed".to_owned()),
                            images: vec![image],
                            ..Default::default()
                        }),
                    );
                }));
            }
            let bot_chat_for_commands = Arc::clone(&bot_chat);
            let bot_processes = Arc::new(bots::bot_processes::BotProcesses::new(
                Arc::new(bots::app_command_host::AppCommandHost::new(
                    app.handle().clone(),
                )),
                lynx_home(app.path().home_dir()?).join("bots"),
            ));
            let free = Arc::clone(&bot_chat_for_commands);
            bot_processes.attach_unrestricted(Box::new(move |session| free.in_core(session)));
            app.manage(Arc::clone(&bot_processes));
            let changed_commands = app.handle().clone();
            use tauri_specta::Event;
            bot_processes.on_changed(Arc::new(move |bot| {
                let _ = bots::bots_events::BotCommandsChanged {
                    bot: bot.to_owned(),
                }
                .emit(&changed_commands);
            }));
            // A command a bot left running that ends by itself wakes the bot, as a finished worker does.
            let waking = Arc::clone(&bot_chat_for_commands);
            let host_wake = app.handle().clone();
            bot_processes.on_ended(Arc::new(
                move |session: &bots::conversation_key::SessionKey, note: &str| {
                    if bots::host_bots::split(session.bot()).is_some() {
                        bots::host_bridge::answer(&host_wake, session, note);
                        return;
                    }
                    waking.wake(session, note);
                    bots::bot_chat::BotChat::kick(Arc::clone(&waking), session.clone());
                },
            ));
            app.manage(Arc::clone(&bot_catalog));
            let trigger_runtime = Arc::new(bots::bot_trigger_runtime::TriggerRuntime::new(
                bot_triggers,
                Arc::clone(&bot_chat),
                Arc::clone(&bot_catalog),
                Arc::clone(&registered),
            ));
            trigger_runtime.attach_starter(chat::triggered_chat::starter(app.handle()));
            let bot_tools = Arc::new(
                bots::bot_tools::BotTools::new(
                    bot_chat,
                    Arc::clone(&registered),
                    announce,
                    bot_processes,
                    bots_dir.clone(),
                )
                .with_catalog(bot_catalog)
                .with_machines(Arc::new(bots::lynx_machines::AppMachines(
                    app.handle().clone(),
                )))
                .on_changed(Box::new({
                    let screen = app.handle().clone();
                    move || {
                        let _ = bots::bots_events::BotsChanged {}.emit(&screen);
                    }
                }))
                .with_private(bots::bot_private::Private {
                    messages: Arc::clone(&app.state::<Arc<bots::bot_private::PrivateMessages>>()),
                    host: Arc::new(bots::bot_private_app::AppPrivate(app.handle().clone())),
                }),
            );
            app.manage(Arc::clone(&bot_tools));
            bots::host_bridge::watch(app.handle().clone());
            let chat_sessions = Arc::clone(&app.state::<Arc<chat::chat_sessions::ChatSessions>>());
            let team_screen = app.handle().clone();
            let chat_tools = Arc::new(chat::chat_tools::ChatTools::new(
                hook_hub.clone(),
                owners.clone(),
                Arc::clone(&team),
                app_image_environment::launch_executable(std::env::current_exe().ok())
                    .map(|path| path.display().to_string()),
                Box::new(move || {
                    let _ = team::team_events::TeamChanged {}.emit(&team_screen);
                }),
            ));
            chat_sessions.connect(chat_tools.clone());
            let browser_tools = Arc::new(browser::AgentToolBridge::new(
                app.handle().clone(),
                Arc::clone(&browser_service),
                Arc::clone(&config),
                owners.clone(),
            ));
            browser_service.set_host_tools(browser_tools.clone(), owners.clone());
            hook_hub.set_tool_handler(Arc::new(
                orchestration::router::ToolRouter::new(browser_tools, orchestration)
                    .with_emulator(Arc::new(emulator::EmulatorToolBridge::new(
                        Arc::clone(&emulator_service),
                        owners.clone(),
                        Arc::clone(&team),
                        app.handle().clone(),
                    )))
                    .with_bots(bot_tools)
                    .with_triggers(trigger_runtime.clone())
                    .with_joins(move |session| {
                        // A bot is in its teams as a bot, never adopted as an agent.
                        if bots::bot_bridge::bot_of_session(session).is_none() {
                            chat_tools.join_team(&chat_sessions, session);
                        }
                    }),
            ));
            // The hub answers a bot's gate requests from the same gate the bridge registers turns with.
            hook_hub.set_gate_handler(mcp_gate.clone());
            trigger_runtime.start();

            let output_channels = Arc::new(terminal::output_channels::OutputChannels::default());
            app.manage(Arc::clone(&output_channels));
            let shell_config = Arc::clone(&config);
            let daemon_config = Arc::clone(&config);
            let daemon = terminal::daemon_host::DaemonHost::new(
                daemon_dir(&lynx_home(app.path().home_dir()?)),
                executable.clone(),
                Arc::new(move || daemon_config.config().terminal.pty_daemon),
            );
            let terminals = TerminalManager::new(
                Arc::new(move || {
                    terminal::Shell::from_config(shell_config.config().terminal.shell.as_deref())
                }),
                Arc::new(TauriEventSink::new(
                    app.handle().clone(),
                    Some(browser_for_events),
                    output_channels,
                )),
                hook_hub,
                owners,
                Some(daemon),
                Some(Arc::clone(&terminal_database)),
            );
            terminals.enable_startup_role_catalog(app.state::<WorkspaceService>().inner().clone());
            terminals.enable_startup_skill_lookup(app.state::<HookTargets>().inner().clone());
            terminals.enable_remote_workspaces(Arc::clone(
                app.state::<Arc<remote::RemoteState>>().inner(),
            ));
            // The Windows release binary is a GUI executable, so it cannot be this foreground job.
            if cfg!(unix)
                && let Some(executable) = executable.clone()
            {
                let directory = lynx_home(app.path().home_dir()?).join("codex-terminals");
                match agents::codex_app_server::Runtime::new(directory, executable) {
                    Ok(runtime) => terminals.enable_codex_app_server(runtime),
                    Err(error) => {
                        log::warn!("could not enable the Codex title connection: {error}")
                    }
                }
            }
            // The team holds the sessions' members, and tells the screen when it changes them.
            {
                use tauri_specta::Event;
                let screen = app.handle().clone();
                terminals.set_session_members(Arc::new(
                    team::team_session_members::TeamSessionMembers::new(
                        Arc::clone(&team),
                        Box::new(move || {
                            let _ = team::team_events::TeamChanged {}.emit(&screen);
                        }),
                    ),
                ));
            }
            app.manage(terminals.clone());
            let wakes = Arc::new(orchestration::agent_wake::AgentWakes::new(
                terminals.clone(),
                reports,
                terminal_database,
            ));
            app.manage(Arc::clone(&wakes));
            // Restore after both are managed: a restored session's status event reaches them from its own thread.
            match orchestration::host::restore_terminals(app.handle()) {
                Ok(()) => wakes.resume_reports(),
                Err(error) => log::error!("Terminal restore was skipped: {error}"),
            }
            let windows = Arc::new(windows::WindowService::new(
                app.handle().clone(),
                windows_database,
            )?);
            app.manage(Arc::clone(&windows));
            if let Err(error) = windows.restore() {
                log::error!("Could not restore app windows: {error}");
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            // Local shells end with the app. The daemon's sessions end too, unless the user kept them.
            if let RunEvent::Exit = event {
                orchestration::host::close_one_task_workers_on_exit(app);
                app.state::<Arc<remote::RemoteState>>().shutdown();
                app.state::<TerminalManager>().quit();
                app.state::<Arc<chat::chat_sessions::ChatSessions>>()
                    .shutdown();
                if let Err(error) = app
                    .state::<Arc<chat::chat_history::ChatHistory>>()
                    .flush_all()
                {
                    log::error!("could not save the chats: {error}");
                }
                app.state::<Arc<browser::BrowserService>>().shutdown();
                app.state::<Arc<emulator::EmulatorService>>().shutdown();
            }
        });
}
