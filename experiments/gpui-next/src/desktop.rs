use crate::{editor::FileEditor, ui::*};
use gpui::prelude::*;
use gpui::*;
use lynx_gpui_next::{
    legacy::{LegacyFolder, LegacyMember, LegacyNote, LegacySnapshot},
    team_layout::{self, Camera, Point as MapPoint},
    terminal::TerminalSession,
    workspace::{self, DiffSide, Repository, Worktree, WorktreeFiles},
};
use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use unicode_segmentation::UnicodeSegmentation;

const TERMINALS: usize = 100;
const FRAME_BUDGET: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Team,
    Terminal,
    Files,
    Changes,
    Notes,
}
impl Route {
    const ALL: [Self; 5] = [
        Self::Team,
        Self::Terminal,
        Self::Files,
        Self::Changes,
        Self::Notes,
    ];
    fn title(self) -> &'static str {
        match self {
            Self::Team => "Team",
            Self::Terminal => "Terminals",
            Self::Files => "Files",
            Self::Changes => "Changes",
            Self::Notes => "Notes",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Changed,
    Untracked,
}
impl Filter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Changed => "Changed",
            Self::Untracked => "Untracked",
        }
    }
}

struct LocalTerminal {
    id: usize,
    name: SharedString,
    path: PathBuf,
    session: TerminalSession,
    revision: u64,
    rows: Vec<SharedString>,
    history: usize,
    rendered_history: usize,
}

#[derive(Clone)]
struct Preview {
    path: PathBuf,
    text: Result<String, String>,
    side: DiffSide,
}

struct Desktop {
    projects: Vec<Repository>,
    selected: Option<PathBuf>,
    folders: Vec<LegacyFolder>,
    project_folders: HashMap<PathBuf, String>,
    workspace: Option<String>,
    workspace_picker: bool,
    members: Vec<LegacyMember>,
    notes: Vec<LegacyNote>,
    selected_note: usize,
    selected_member: Option<String>,
    route: Route,
    sidebar: bool,
    index: WorktreeFiles,
    index_request: u64,
    file_request: u64,
    index_loading: bool,
    preview: Option<Preview>,
    editor: Option<Entity<FileEditor>>,
    selected_file: Option<PathBuf>,
    filter: Filter,
    query: String,
    file_focus: FocusHandle,
    terminal_focus: FocusHandle,
    tabs: Vec<LocalTerminal>,
    selected_tab: Option<usize>,
    next_id: usize,
    terminal_start: usize,
    initial_terminal: bool,
    pending: usize,
    banner: Option<String>,
    camera: Camera,
    pan_at: Option<Point<Pixels>>,
    inline_terminal: bool,
}

impl Desktop {
    fn new(cx: &mut Context<Self>, initial_terminal: bool) -> Self {
        Self {
            projects: Vec::new(),
            selected: None,
            folders: Vec::new(),
            project_folders: HashMap::new(),
            workspace: None,
            workspace_picker: false,
            members: Vec::new(),
            notes: Vec::new(),
            selected_note: 0,
            selected_member: None,
            route: Route::Team,
            sidebar: true,
            index: WorktreeFiles::default(),
            index_request: 0,
            file_request: 0,
            index_loading: false,
            preview: None,
            editor: None,
            selected_file: None,
            filter: Filter::All,
            query: String::new(),
            file_focus: cx.focus_handle(),
            terminal_focus: cx.focus_handle(),
            tabs: Vec::new(),
            selected_tab: None,
            next_id: 1,
            terminal_start: 0,
            initial_terminal,
            pending: 0,
            banner: None,
            camera: Camera::default(),
            pan_at: None,
            inline_terminal: false,
        }
    }

    fn worktree(&self) -> Option<&Path> {
        self.selected.as_deref()
    }
    fn current_branch(&self) -> String {
        self.projects
            .iter()
            .flat_map(|repo| &repo.worktrees)
            .find(|tree| Some(tree.path.as_path()) == self.worktree())
            .map_or_else(|| "No worktree selected".into(), |tree| tree.branch.clone())
    }

    fn add_repository(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.pending += 1;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |weak, cx| {
            let result = executor.spawn(async move { Repository::open(&path) }).await;
            let _ = weak.update(cx, |this, cx| {
                this.pending = this.pending.saturating_sub(1);
                match result {
                    Ok(repo) => this.insert_repository(repo, cx),
                    Err(error) => {
                        this.banner = Some(format!("Could not open repository: {error:#}"))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_profile(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.pending += 1;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |weak, cx| {
            let result = executor
                .spawn(async move { LegacySnapshot::read(&path) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.pending = this.pending.saturating_sub(1);
                match result {
                    Ok(snapshot) => {
                        let imported = snapshot.projects.len();
                        this.folders = snapshot.folders;
                        this.project_folders = snapshot
                            .projects
                            .iter()
                            .filter_map(|project| {
                                project
                                    .folder_id
                                    .as_ref()
                                    .map(|id| (project.path.clone(), id.clone()))
                            })
                            .collect();
                        this.workspace = None;
                        for project in snapshot.projects {
                            this.insert_repository(
                                Repository {
                                    name: project.name,
                                    root: project.path,
                                    worktrees: project
                                        .worktrees
                                        .into_iter()
                                        .map(|tree| Worktree {
                                            path: tree.path,
                                            branch: tree
                                                .branch
                                                .unwrap_or_else(|| "Detached HEAD".into()),
                                            main: tree.is_main,
                                        })
                                        .collect(),
                                },
                                cx,
                            );
                        }
                        this.members = snapshot.members;
                        this.notes = snapshot.notes;
                        let warnings = snapshot.warnings.len();
                        this.banner = Some(if warnings == 0 {
                            format!("Imported {imported} projects from a read-only snapshot.")
                        } else {
                            format!(
                                "Imported {imported} projects with {warnings} warnings. {}",
                                snapshot.warnings[0]
                            )
                        });
                    }
                    Err(error) => this.banner = Some(format!("Could not import profile: {error}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_path(&mut self, profile: bool, cx: &mut Context<Self>) {
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: profile,
            directories: !profile,
            multiple: false,
            prompt: Some(
                if profile {
                    "Select Lynx app.db (read-only)"
                } else {
                    "Select a Git project"
                }
                .into(),
            ),
        });
        cx.spawn(async move |weak, cx| {
            if let Ok(result) = selection.await {
                let _ = weak.update(cx, |this, cx| match result {
                    Ok(Some(mut paths)) if !paths.is_empty() => {
                        let path = paths.remove(0);
                        if profile {
                            this.import_profile(path, cx);
                        } else {
                            this.add_repository(path, cx);
                        }
                    }
                    Err(error) => {
                        this.banner = Some(format!(
                            "File picker unavailable: {error}. Use --repo or --profile-db."
                        ));
                        cx.notify();
                    }
                    _ => {}
                });
            }
        })
        .detach();
    }

    fn insert_repository(&mut self, repo: Repository, cx: &mut Context<Self>) {
        let first = repo.worktrees.first().map(|tree| tree.path.clone());
        if let Some(known) = self
            .projects
            .iter_mut()
            .find(|other| other.root == repo.root)
        {
            *known = repo;
        } else {
            self.projects.push(repo);
        }
        if self.selected.is_none()
            && let Some(root) = first
        {
            self.switch_worktree(root, cx);
            if self.initial_terminal {
                self.initial_terminal = false;
                self.open_terminal("Shell", cx);
            }
        }
    }

    fn switch_worktree(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.selected.as_ref() == Some(&path) {
            return;
        }
        if !self.can_replace_editor(cx) {
            return;
        }
        self.editor = None;
        self.selected = Some(path.clone());
        self.selected_tab = self
            .tabs
            .iter()
            .find(|entry| entry.path == path)
            .map(|entry| entry.id);
        self.index = WorktreeFiles::default();
        self.preview = None;
        self.selected_file = None;
        self.selected_note = 0;
        self.selected_member = None;
        self.inline_terminal = false;
        self.camera = Camera::default();
        self.file_request = self.file_request.wrapping_add(1);
        self.load_index(cx);
        cx.notify();
    }

    fn load_index(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        self.index_request = self.index_request.wrapping_add(1);
        let ticket = self.index_request;
        self.index_loading = true;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |weak, cx| {
            let result = executor
                .spawn(async move { WorktreeFiles::read(&path) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.index_request != ticket {
                    return;
                }
                this.index_loading = false;
                match result {
                    Ok(index) => this.index = index,
                    Err(error) => this.banner = Some(format!("Could not read worktree: {error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_route(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.route = route;
        if route == Route::Terminal {
            window.focus(&self.terminal_focus);
            if let Some(id) = self.selected_tab {
                self.refresh_terminal(id);
            }
        }
        cx.notify();
    }

    fn can_replace_editor(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(editor) = &self.editor
            && editor.read(cx).is_dirty()
        {
            self.route = Route::Files;
            self.banner = Some(format!(
                "Save changes to {} before opening another file or worktree.",
                editor.read(cx).relative().display()
            ));
            cx.notify();
            return false;
        }
        true
    }

    fn edit_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.selected.clone() else {
            return;
        };
        if let Some(editor) = &self.editor
            && editor.read(cx).relative() == path
        {
            window.focus(&editor.read(cx).focus_handle(cx));
            return;
        }
        if !self.can_replace_editor(cx) {
            return;
        }
        let editor = cx.new(|cx| FileEditor::open(&root, &path, cx));
        window.focus(&editor.read(cx).focus_handle(cx));
        self.editor = Some(editor);
        cx.notify();
    }

    fn open_diff(&mut self, path: PathBuf, side: DiffSide, cx: &mut Context<Self>) {
        let Some(root) = self.selected.clone() else {
            return;
        };
        self.selected_file = Some(path.clone());
        self.preview = None;
        self.file_request = self.file_request.wrapping_add(1);
        let ticket = self.file_request;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |weak, cx| {
            let result = executor
                .spawn(async move {
                    let text = workspace::read_diff(&root, &path, side);
                    Preview {
                        path,
                        side,
                        text: text.map_err(|error| format!("{error:#}")),
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if ticket == this.file_request {
                    this.preview = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn open_terminal(&mut self, kind: &'static str, cx: &mut Context<Self>) {
        let Some(path) = self.selected.clone() else {
            self.banner = Some("Open a Git project before starting a terminal.".into());
            cx.notify();
            return;
        };
        if self.terminal_start + self.tabs.len() >= TERMINALS {
            self.banner = Some(format!("Close a terminal first (limit: {TERMINALS})."));
            cx.notify();
            return;
        }
        let program = match kind {
            "Codex" => "codex".into(),
            "Claude" => "claude".into(),
            _ => local_shell(),
        };
        let cwd = path.clone();
        if self.terminal_start >= 4 {
            self.banner = Some(
                "Four terminal starts are already in progress. Wait a moment and retry.".into(),
            );
            cx.notify();
            return;
        }
        self.terminal_start += 1;
        let initiating_route = self.route;
        let id = self.next_id;
        self.next_id += 1;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |weak, cx| {
            let result = executor
                .spawn(async move { TerminalSession::spawn(&cwd, &program, &[]) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.terminal_start = this.terminal_start.saturating_sub(1);
                match result {
                    Ok(session) => {
                        let updates = session.updates();
                        let active = this.worktree() == Some(path.as_path());
                        this.tabs.push(LocalTerminal {
                            id,
                            name: format!("{kind} {id}").into(),
                            path,
                            session,
                            revision: 0,
                            rows: Vec::new(),
                            history: 0,
                            rendered_history: 0,
                        });
                        if active && this.route == initiating_route {
                            this.selected_tab = Some(id);
                            if initiating_route == Route::Team {
                                this.selected_member = Some(format!("local:{id}"));
                                this.inline_terminal = true;
                            } else {
                                this.route = Route::Terminal;
                            }
                            this.refresh_terminal(id);
                        }
                        let executor = cx.background_executor().clone();
                        cx.spawn(async move |weak, cx| {
                            while updates.recv().await.is_ok() {
                                let ended = updates.is_closed();
                                if weak
                                    .update(cx, |this, cx| {
                                        let visible = this.route == Route::Terminal
                                            || (this.route == Route::Team && this.inline_terminal);
                                        if (visible
                                            && this.selected_tab == Some(id)
                                            && this.refresh_terminal(id))
                                            || ended
                                        {
                                            cx.notify();
                                        }
                                    })
                                    .is_err()
                                {
                                    break;
                                }
                                executor.timer(FRAME_BUDGET).await;
                            }
                            // The final channel close can race its last event; refresh exit state even if no item remains.
                            let _ = weak.update(cx, |this, cx| {
                                if this.selected_tab == Some(id)
                                    && (this.route == Route::Terminal
                                        || (this.route == Route::Team && this.inline_terminal))
                                {
                                    this.refresh_terminal(id);
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    }
                    Err(error) => this.banner = Some(format!("Could not start {kind}: {error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn refresh_terminal(&mut self, id: usize) -> bool {
        let Some(entry) = self.tabs.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        if entry.revision == entry.session.revision() && entry.history == entry.rendered_history {
            return false;
        }
        let Some(frame) = entry.session.snapshot_at(entry.history) else {
            return false;
        };
        entry.revision = frame.revision;
        entry.rendered_history = entry.history;
        entry.rows = frame.rows.into_iter().map(SharedString::from).collect();
        true
    }

    fn select_terminal(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_tab = Some(id);
        self.set_route(Route::Terminal, window, cx);
    }

    fn close_terminal(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(index) = self.tabs.iter().position(|entry| entry.id == id) {
            self.tabs.remove(index);
        }
        if self.selected_tab == Some(id) {
            self.inline_terminal = false;
            self.selected_member = None;
            let worktree = self.selected.as_deref();
            self.selected_tab = self
                .tabs
                .iter()
                .rev()
                .find(|entry| Some(entry.path.as_path()) == worktree)
                .map(|entry| entry.id);
            if let Some(id) = self.selected_tab {
                self.refresh_terminal(id);
            }
        }
        cx.notify();
    }

    fn terminal_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self
            .tabs
            .iter()
            .find(|entry| Some(entry.id) == self.selected_tab)
        else {
            return;
        };
        let key = event.keystroke.key.as_str();
        let mods = &event.keystroke.modifiers;
        let bytes = if mods.secondary() && mods.shift && key == "v" {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .map(String::into_bytes)
        } else if mods.control && key.len() == 1 && key.as_bytes()[0].is_ascii_lowercase() {
            Some(vec![key.as_bytes()[0] - b'a' + 1])
        } else {
            let escape = match key {
                "enter" => Some("\r"),
                "backspace" => Some("\x7f"),
                "tab" => Some("\t"),
                "escape" => Some("\x1b"),
                "up" => Some("\x1b[A"),
                "down" => Some("\x1b[B"),
                "right" => Some("\x1b[C"),
                "left" => Some("\x1b[D"),
                "home" => Some("\x1b[H"),
                "end" => Some("\x1b[F"),
                "pageup" => Some("\x1b[5~"),
                "pagedown" => Some("\x1b[6~"),
                "delete" => Some("\x1b[3~"),
                _ => None,
            };
            escape.map(|text| text.as_bytes().to_vec()).or_else(|| {
                event
                    .keystroke
                    .key_char
                    .as_ref()
                    .map(|text| text.as_bytes().to_vec())
            })
        };
        if let Some(bytes) = bytes {
            if let Err(error) = tab.session.input(&bytes) {
                self.banner = Some(error.to_string());
                cx.notify();
            }
            cx.stop_propagation();
        }
    }

    fn history(&mut self, delta: i32, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .tabs
            .iter_mut()
            .find(|entry| Some(entry.id) == self.selected_tab)
        {
            tab.history = (tab.history as i32 + delta).clamp(0, 1_000) as usize;
            let id = tab.id;
            self.refresh_terminal(id);
            cx.notify();
        }
    }

    fn search_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => self.query.clear(),
            "backspace" => {
                if let Some((index, _)) = self.query.grapheme_indices(true).next_back() {
                    self.query.truncate(index);
                }
            }
            _ if event.keystroke.modifiers.secondary() && key == "v" => {
                if let Some(value) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.query
                        .extend(value.chars().filter(|c| !c.is_control()).take(160));
                }
            }
            _ if !event.keystroke.modifiers.secondary() => {
                if let Some(text) = &event.keystroke.key_char {
                    self.query
                        .extend(text.chars().filter(|c| !c.is_control()).take(160));
                }
            }
            _ => (),
        }
        if let Some((index, _)) = self.query.grapheme_indices(true).nth(160) {
            self.query.truncate(index);
        }
        cx.stop_propagation();
        cx.notify();
    }
}

fn local_shell() -> String {
    #[cfg(windows)]
    let variable = ("COMSPEC", "cmd.exe");
    #[cfg(not(windows))]
    let variable = ("SHELL", "/bin/sh");
    env::var(variable.0)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or(variable.1.into())
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < px(970.);
        let workspace_count = self
            .projects
            .iter()
            .map(|repo| repo.worktrees.len())
            .sum::<usize>();
        let local = self
            .tabs
            .iter()
            .filter(|entry| !entry.session.exited())
            .count();
        let branch = self.current_branch();
        let root = self
            .worktree()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let content = match self.route {
            Route::Team => self.team(window, cx).into_any_element(),
            Route::Terminal => self.terminal(window, cx).into_any_element(),
            Route::Files => self.files(false, cx).into_any_element(),
            Route::Changes => self.files(true, cx).into_any_element(),
            Route::Notes => self.notes(cx).into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(13.))
            .child(
                div()
                    .h_12()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .bg(rgb(SURFACE))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .w(px(28.))
                            .h(px(27.))
                            .rounded_md()
                            .bg(rgb(ACCENT))
                            .text_color(rgb(BG))
                            .font_weight(FontWeight::BOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child("L"),
                    )
                    .child(div().w(px(89.)).font_weight(FontWeight::BOLD).child("Lynx"))
                    .child(button("toggle-sidebar", "Projects", self.sidebar).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.sidebar = !this.sidebar;
                            cx.notify();
                        }),
                    ))
                    .children(Route::ALL.into_iter().map(|route| {
                        button(route.title(), route.title(), route == self.route).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.set_route(route, window, cx)
                            }),
                        )
                    }))
                    .child(div().flex_1())
                    .when(!compact, |bar| bar.child(small("GPUI PREVIEW"))),
            )
            .when_some(self.banner.clone(), |shell, banner| {
                shell.child(
                    div()
                        .h(px(34.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .bg(rgb(CARD))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(dot(ACCENT))
                        .child(div().min_w_0().flex_1().truncate().child(banner))
                        .child(
                            button("dismiss-banner", "Dismiss", false).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.banner = None;
                                    cx.notify();
                                },
                            )),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(
                        self.sidebar && (!compact || window.viewport_size().width > px(660.)),
                        |row| row.child(self.sidebar(cx)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(43.))
                                    .flex_shrink_0()
                                    .px_4()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(branch),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .text_size(px(11.))
                                            .text_color(rgb(DIM))
                                            .child(root),
                                    )
                                    .when(self.pending > 0, |row| row.child(small("Loading…")))
                                    .when(self.worktree().is_some(), |row| {
                                        row.child(
                                            button("reload-worktree", "Refresh", false).on_click(
                                                cx.listener(|this, _, _, cx| this.load_index(cx)),
                                            ),
                                        )
                                    }),
                            )
                            .child(div().min_h_0().flex_1().overflow_hidden().child(content)),
                    ),
            )
            .child(
                div()
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .bg(rgb(SURFACE))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(dot(if local != 0 { LIVE } else { DIM }))
                    .child(small(format!(
                        "{local} live  ·  {workspace_count} worktrees"
                    )))
                    .child(div().flex_1())
                    .child(small("LOCAL PROFILE  /  NATIVE RUST")),
            )
    }
}

impl Desktop {
    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace_label = self
            .workspace
            .as_ref()
            .and_then(|id| self.folders.iter().find(|folder| &folder.id == id))
            .map_or("All workspaces", |folder| folder.name.as_str());
        let mut list = div()
            .id("worktrees")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2();
        if self.projects.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_4()
                    .text_color(rgb(MUTED))
                    .child("No projects yet. Open a local Git folder to start."),
            );
        }
        let mut last_group = None::<String>;
        for (index, repo) in self.projects.iter().enumerate() {
            let folder = self
                .project_folders
                .get(&repo.root)
                .and_then(|id| self.folders.iter().find(|folder| &folder.id == id));
            let parent = folder.and_then(|folder| folder.parent_id.as_ref());
            let workspace = parent.or_else(|| folder.map(|folder| &folder.id));
            if self.workspace.is_some() && self.workspace.as_ref() != workspace {
                continue;
            }
            let group = folder.map(|folder| folder.name.clone());
            if group != last_group {
                if let Some(group) = group.as_ref() {
                    list = list.child(
                        div()
                            .px_2()
                            .pt_2()
                            .pb_1()
                            .child(section(group.to_uppercase())),
                    );
                }
                last_group = group;
            }
            let mut group = div().pb_3().child(
                div()
                    .px_2()
                    .py_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(repo.name.clone()),
            );
            for (row, tree) in repo.worktrees.iter().enumerate() {
                let path = tree.path.clone();
                let active = self.worktree() == Some(path.as_path());
                let live = self
                    .tabs
                    .iter()
                    .any(|entry| entry.path == path && !entry.session.exited());
                group = group.child(
                    button(
                        ("project-worktree", index * 10_000 + row),
                        tree.branch.clone(),
                        active,
                    )
                    .w_full()
                    .justify_between()
                    .child(dot(if live {
                        LIVE
                    } else if active {
                        ACCENT
                    } else {
                        DIM
                    }))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.switch_worktree(path.clone(), cx)),
                    ),
                );
            }
            list = list.child(group);
        }
        let mut sidebar = div()
            .w(px(231.))
            .flex_shrink_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(SURFACE))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .h(px(43.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section("WORKSPACES"))
                    .child(
                        button("new-project", "+ Open", false)
                            .on_click(cx.listener(|this, _, _, cx| this.pick_path(false, cx))),
                    ),
            );
        if !self.folders.is_empty() {
            sidebar = sidebar.child(
                div().pb_2().px_3().child(
                    button(
                        "active-workspace",
                        format!("{workspace_label}  ▾"),
                        self.workspace_picker,
                    )
                    .w_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.workspace_picker = !this.workspace_picker;
                        cx.notify();
                    })),
                ),
            );
            if self.workspace_picker {
                let mut choices = div()
                    .id("workspace-choices")
                    .mx_2()
                    .mb_2()
                    .max_h(px(180.))
                    .overflow_y_scroll()
                    .rounded_lg()
                    .bg(rgb(CARD))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .p_1()
                    .child(
                        button("all-workspaces", "All workspaces", self.workspace.is_none())
                            .w_full()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.workspace = None;
                                this.workspace_picker = false;
                                cx.notify();
                            })),
                    );
                for (index, folder) in self
                    .folders
                    .iter()
                    .filter(|folder| folder.parent_id.is_none())
                    .enumerate()
                {
                    let id = folder.id.clone();
                    choices = choices.child(
                        button(
                            ("workspace-choice", index),
                            folder.name.clone(),
                            self.workspace.as_ref() == Some(&id),
                        )
                        .w_full()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workspace = Some(id.clone());
                            this.workspace_picker = false;
                            cx.notify();
                        })),
                    );
                }
                sidebar = sidebar.child(choices);
            }
        }
        sidebar.child(list).child(
            div()
                .p_2()
                .border_t_1()
                .border_color(rgb(BORDER))
                .child(
                    button("import-profile", "Import Lynx profile…", false)
                        .on_click(cx.listener(|this, _, _, cx| this.pick_path(true, cx))),
                )
                .child(
                    div()
                        .pl_2()
                        .pt_1()
                        .child(small("Reads app.db without modifying it.")),
                ),
        )
    }

    fn open_actions(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                button("start-shell", "+ Shell", true)
                    .on_click(cx.listener(|this, _, _, cx| this.open_terminal("Shell", cx))),
            )
            .child(
                button("start-codex", "+ Codex", false)
                    .on_click(cx.listener(|this, _, _, cx| this.open_terminal("Codex", cx))),
            )
            .child(
                button("start-claude", "+ Claude", false)
                    .on_click(cx.listener(|this, _, _, cx| this.open_terminal("Claude", cx))),
            )
    }

    fn terminal(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self.worktree();
        let tab = self
            .tabs
            .iter()
            .find(|entry| Some(entry.id) == self.selected_tab);
        let expand = self.route == Route::Terminal && window.viewport_size().width > px(910.);
        div().size_full().flex().flex_col()
            .child(div().flex().items_center().gap_1().h(px(37.)).px_2().bg(rgb(SURFACE)).border_b_1().border_color(rgb(BORDER))
                .child(self.open_actions(cx))
                .child(div().id("terminal-tabs").flex().flex_1().min_w_0().gap_1().overflow_x_scroll()
                    .children(self.tabs.iter().filter(|entry| Some(entry.path.as_path()) == root).map(|entry| {
                        let id = entry.id;
                        button(("terminal-tab", id), entry.name.clone(), Some(id) == self.selected_tab).flex_shrink_0()
                            .child(dot(if entry.session.exited() {DIM} else {LIVE}))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.route == Route::Team {
                                    this.toggle_inline_terminal(id, window, cx, false);
                                } else {
                                    this.select_terminal(id, window, cx);
                                }
                            }))
                    })))
                .when(expand && tab.is_some(), |bar| bar
                    .child(button("terminal-history-up", "Earlier", false).on_click(cx.listener(|this, _, _, cx| this.history(12, cx))))
                    .child(button("terminal-history-end", "Live", false).on_click(cx.listener(|this, _, _, cx| this.history(-1_000, cx)))))
                .when_some(tab.map(|entry| entry.id), |bar, id| bar.child(button("close-terminal", "Close", false).on_click(cx.listener(move |this, _, _, cx| this.close_terminal(id, cx))))))
            .child(div().id("native-terminal").track_focus(&self.terminal_focus).on_key_down(cx.listener(Self::terminal_key))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| { window.focus(&this.terminal_focus); cx.notify(); }))
                .flex_1().min_h_0().overflow_scroll().p_4().bg(rgb(BG))
                .when_some(tab, |view, tab| view
                    .child(div().text_color(rgb(MUTED)).pb_3().child(if tab.session.exited() {"Process exited".into()} else if tab.history != 0 {format!("Scrollback • {} rows above live",tab.history)} else {"Live PTY · click to focus".into()}))
                    .child(div().font_family(MONO).text_size(px(13.)).line_height(px(18.))
                        .children(tab.rows.iter().cloned().map(|row| div().h(px(18.)).whitespace_nowrap().child(row)))))
                .when(tab.is_none(), |view| view.child(empty("No terminal open", "Open a shell, Codex, or Claude for this worktree. Agent CLIs use their own login."))))
    }

    fn files(&self, diff: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let needle = self.query.trim().to_lowercase();
        let accepts = |path: &Path| {
            needle.is_empty() || path.to_string_lossy().to_lowercase().contains(&needle)
        };
        let data: Vec<(PathBuf, String)> = match (diff, self.filter) {
            (false, Filter::All) => self
                .index
                .files
                .iter()
                .filter(|path| accepts(path))
                .map(|path| (path.clone(), String::new()))
                .collect(),
            _ => self
                .index
                .changes
                .iter()
                .filter(|change| {
                    accepts(&change.path)
                        && match self.filter {
                            Filter::All => true,
                            Filter::Changed => change.index != '?',
                            Filter::Untracked => change.index == '?',
                        }
                })
                .map(|change| {
                    (
                        change.path.clone(),
                        format!("{}{}", change.index, change.working),
                    )
                })
                .collect(),
        };
        let title = if diff { "CHANGES" } else { "FILES" };
        let selected = if diff {
            self.selected_file.clone()
        } else {
            self.editor
                .as_ref()
                .map(|editor| editor.read(cx).relative().to_owned())
        };
        let len = data.len();
        let data = Arc::new(data);
        let weak = cx.weak_entity();
        let list = uniform_list("file-results", len, move |range, _, _| {
            range
                .filter_map(|index| data.get(index).map(|(path, status)| (index, path, status)))
                .map(|(index, path, status)| {
                    let chosen = selected.as_ref() == Some(path);
                    let target = path.clone();
                    let weak = weak.clone();
                    div()
                        .id(("file-row", index))
                        .h(px(28.))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .text_color(rgb(if chosen { TEXT } else { MUTED }))
                        .bg(rgb(if chosen { HOVER } else { SURFACE }))
                        .cursor_pointer()
                        .rounded_md()
                        .hover(|view| view.bg(rgb(HOVER)))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(path.display().to_string()),
                        )
                        .child(
                            div()
                                .text_color(rgb(WARNING))
                                .text_size(px(11.))
                                .child(status.clone()),
                        )
                        .on_click(move |_, window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if diff {
                                    this.open_diff(target.clone(), DiffSide::Working, cx);
                                } else {
                                    this.edit_file(target.clone(), window, cx);
                                }
                            });
                        })
                })
                .collect::<Vec<_>>()
        })
        .size_full();
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(px(281.))
                    .flex_shrink_0()
                    .bg(rgb(SURFACE))
                    .border_r_1()
                    .border_color(rgb(BORDER))
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .child(
                        div()
                            .h(px(35.))
                            .px_3()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(section(title))
                            .child(small(if self.index_loading {
                                "Loading…".into()
                            } else {
                                format!("{len} shown")
                            })),
                    )
                    .child(
                        div()
                            .id("search-files")
                            .track_focus(&self.file_focus)
                            .on_key_down(cx.listener(Self::search_key))
                            .on_click(cx.listener(|this, _, window, cx| {
                                window.focus(&this.file_focus);
                                cx.notify();
                            }))
                            .mx_2()
                            .h(px(30.))
                            .px_2()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .rounded_md()
                            .bg(rgb(BG))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .text_color(rgb(if self.query.is_empty() { DIM } else { TEXT }))
                            .truncate()
                            .child(if self.query.is_empty() {
                                "Search file paths…".into()
                            } else {
                                self.query.clone()
                            }),
                    )
                    .child(
                        div().flex().gap_1().px_2().py_2().children(
                            [Filter::All, Filter::Changed, Filter::Untracked]
                                .into_iter()
                                .map(|filter| {
                                    button(filter.label(), filter.label(), self.filter == filter)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.filter = filter;
                                            cx.notify();
                                        }))
                                }),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .px_2()
                            .overflow_hidden()
                            .when(len == 0, |view| {
                                view.child(div().px_2().py_2().child(small("No matching files.")))
                            })
                            .when(len != 0, |view| view.child(list)),
                    )
                    .when(self.index.truncated, |view| {
                        view.child(
                            div()
                                .px_3()
                                .py_2()
                                .child(small("List capped at 4,000 files.")),
                        )
                    }),
            )
            .child(div().min_w_0().flex_1().min_h_0().flex().flex_col().child(
                if let Some(editor) = self.editor.as_ref().filter(|_| !diff) {
                    editor.clone().into_any_element()
                } else {
                    self.file_preview(diff, cx).into_any_element()
                },
            ))
    }

    fn file_preview(&self, diff: bool, cx: &mut Context<Self>) -> Div {
        let header = if diff {
            self.preview
                .as_ref()
                .map(|p| p.path.display().to_string())
                .or_else(|| {
                    self.selected_file
                        .as_ref()
                        .map(|path| path.display().to_string())
                })
        } else {
            None
        };
        let view = div().size_full().flex().flex_col().min_h_0();
        let Some(header) = header else {
            return view.child(empty(
                if diff {
                    "Review a change"
                } else {
                    "Open a file"
                },
                if diff {
                    "Choose a path for a read-only Git diff. Index and worktree are kept separate."
                } else {
                    "Choose a path in the explorer. Gitignored files are hidden."
                },
            ));
        };
        view.child(
            div()
                .h(px(38.))
                .flex_shrink_0()
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .bg(rgb(SURFACE))
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(div().min_w_0().flex_1().truncate().child(header))
                .when(diff, |bar| {
                    let active = self.preview.as_ref().map(|p| p.side);
                    bar.children(
                        [
                            (DiffSide::Working, "Unstaged"),
                            (DiffSide::Staged, "Staged"),
                        ]
                        .into_iter()
                        .map(|(side, label)| {
                            button(label, label, active == Some(side)).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(path) = this.selected_file.clone() {
                                        this.open_diff(path, side, cx);
                                    }
                                },
                            ))
                        }),
                    )
                }),
        )
        .child(
            div()
                .id("file-content")
                .min_h_0()
                .flex_1()
                .overflow_scroll()
                .p_3()
                .when(self.preview.is_none(), |body| {
                    body.child(small("Reading worktree…"))
                })
                .when_some(self.preview.as_ref(), |body, preview| match &preview.text {
                    Err(error) => body.child(div().text_color(rgb(ERROR)).child(error.clone())),
                    Ok(text) if text.is_empty() && diff => {
                        body.child(small("No diff for this side."))
                    }
                    Ok(text) => body.child(
                        div()
                            .font_family(MONO)
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .children(text.lines().take(2_000).enumerate().map(|(index, line)| {
                                let color = if diff && line.starts_with('+') {
                                    LIVE
                                } else if diff && line.starts_with('-') {
                                    ERROR
                                } else if diff && line.starts_with('@') {
                                    ACCENT
                                } else {
                                    TEXT
                                };
                                div()
                                    .flex()
                                    .gap_3()
                                    .h(px(18.))
                                    .min_w_full()
                                    .whitespace_nowrap()
                                    .child(
                                        div()
                                            .w(px(31.))
                                            .text_color(rgb(DIM))
                                            .child(format!("{:>4}", index + 1)),
                                    )
                                    .child(div().text_color(rgb(color)).child(line.to_owned()))
                            }))
                            .when(text.lines().count() > 2_000, |body| {
                                body.child(small("Preview capped at 2,000 lines."))
                            }),
                    ),
                }),
        )
    }
}

fn empty(title: &'static str, text: &'static str) -> Div {
    div()
        .h_full()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .p_6()
        .child(
            div()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .pt_2()
                .max_w(px(420.))
                .text_color(rgb(MUTED))
                .child(text),
        )
}

#[derive(Clone)]
struct TeamNode {
    key: String,
    parent: Option<String>,
    name: String,
    kind: String,
    status: String,
    active: bool,
    terminal: Option<usize>,
}

impl Desktop {
    fn toggle_inline_terminal(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        collapse: bool,
    ) {
        if collapse && self.inline_terminal && self.selected_tab == Some(id) {
            self.inline_terminal = false;
        } else {
            self.inline_terminal = true;
            self.selected_member = Some(format!("local:{id}"));
            self.selected_tab = Some(id);
            self.refresh_terminal(id);
            window.focus(&self.terminal_focus);
        }
        cx.notify();
    }

    fn team(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let worktree = self.worktree();
        let mut nodes: Vec<TeamNode> = self
            .members
            .iter()
            .filter(|member| Some(member.worktree.as_path()) == worktree)
            .take(128)
            .map(|member| TeamNode {
                key: format!("saved:{}", member.id),
                parent: member.parent_id.as_ref().map(|id| format!("saved:{id}")),
                name: member.role.clone(),
                kind: if member.orchestrator {
                    "Orchestrator".into()
                } else {
                    member
                        .harness
                        .clone()
                        .unwrap_or_else(|| member.kind.clone())
                },
                status: member.task_state.as_deref().map_or_else(
                    || "Saved team role".into(),
                    |state| format!("Saved · {state}"),
                ),
                active: false,
                terminal: None,
            })
            .collect();
        nodes.extend(
            self.tabs
                .iter()
                .filter(|entry| Some(entry.path.as_path()) == worktree)
                .map(|entry| TeamNode {
                    key: format!("local:{}", entry.id),
                    parent: None,
                    name: entry.name.to_string(),
                    kind: "Local PTY".into(),
                    status: if entry.session.exited() {
                        "Exited".into()
                    } else {
                        "Process running".into()
                    },
                    active: !entry.session.exited(),
                    terminal: Some(entry.id),
                }),
        );
        let selected = nodes
            .iter()
            .find(|node| self.selected_member.as_deref() == Some(node.key.as_str()));
        let dimensions = window.viewport_size();
        let wide = dimensions.width >= px(1100.);
        let side = self.sidebar && dimensions.width > px(660.);
        let dock = self.inline_terminal && self.selected_tab.is_some();
        let inspect = !dock && wide && selected.is_some_and(|n| n.terminal.is_none());
        let dock_height = (f32::from(dimensions.height) * 0.37).clamp(190., 290.);
        let viewport = MapPoint {
            x: (f32::from(dimensions.width)
                - if side { 231. } else { 0. }
                - if dock && wide {
                    465.
                } else if inspect {
                    207.
                } else {
                    0.
                })
            .max(1.),
            y: (f32::from(dimensions.height)
                - 159.
                - if self.banner.is_some() { 34. } else { 0. }
                - if dock && !wide { dock_height } else { 0. })
            .max(1.),
        };
        let inputs = nodes
            .iter()
            .map(|node| (node.key.as_str(), node.parent.as_deref()))
            .collect::<Vec<_>>();
        let layout = team_layout::place(&inputs);
        let extent = layout.extent;
        self.camera.clamp(extent, viewport);
        let camera = self.camera;
        let zoom = camera.zoom;
        let node_w = team_layout::NODE_W * zoom;
        let node_h = team_layout::NODE_H * zoom;
        let visible = |index: usize| camera.contains(layout.nodes[index], viewport);
        let edges = layout
            .edges
            .iter()
            .map(|&(a, b)| {
                (
                    camera.project(layout.nodes[a]),
                    camera.project(layout.nodes[b]),
                )
            })
            .filter(|(a, b)| {
                a.x.min(b.x) < viewport.x
                    && a.x.max(b.x) + node_w > 0.
                    && a.y.min(b.y) < viewport.y
                    && a.y.max(b.y) + node_h > 0.
            })
            .collect::<Vec<_>>();
        let cards = div()
            .relative()
            .size_full()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let mut path = PathBuilder::stroke(px(1.25));
                        for (a, b) in edges {
                            let ax = a.x + node_w * 0.5;
                            let bx = b.x + node_w * 0.5;
                            let ay = a.y + node_h;
                            let by = b.y;
                            let mid = (ay + by) * 0.5;
                            path.move_to(bounds.origin + point(px(ax), px(ay)));
                            path.line_to(bounds.origin + point(px(ax), px(mid)));
                            path.line_to(bounds.origin + point(px(bx), px(mid)));
                            path.line_to(bounds.origin + point(px(bx), px(by)));
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(BORDER));
                        }
                    },
                )
                .absolute()
                .size_full()
                .top_0()
                .left_0(),
            )
            .children(nodes.iter().enumerate().filter(|(i, _)| visible(*i)).map(
                |(index, node)| {
                    let position = camera.project(layout.nodes[index]);
                    let chosen = self.selected_member.as_deref() == Some(node.key.as_str());
                    let key = node.key.clone();
                    let terminal = node.terminal;
                    div()
                        .id(("team-node", index))
                        .absolute()
                        .left(px(position.x))
                        .top(px(position.y))
                        .w(px(node_w))
                        .h(px(node_h))
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .gap(px(4. * zoom))
                        .px(px(12. * zoom))
                        .py(px(8. * zoom))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(if chosen { ACCENT } else { BORDER }))
                        .bg(rgb(CARD))
                        .text_size(px((13. * zoom).max(6.)))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(HOVER)))
                        .when(zoom >= 0.55, |node_view| {
                            node_view.child(
                                div()
                                    .text_color(rgb(DIM))
                                    .text_size(px((10. * zoom).max(7.)))
                                    .truncate()
                                    .child(node.kind.to_uppercase()),
                            )
                        })
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(node.name.clone()),
                        )
                        .when(zoom >= 0.55, |node_view| {
                            node_view.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_color(rgb(MUTED))
                                    .text_size(px((11. * zoom).max(7.)))
                                    .child(dot(if node.active { LIVE } else { DIM }))
                                    .child(div().truncate().child(node.status.clone())),
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(id) = terminal {
                                this.toggle_inline_terminal(id, window, cx, true);
                            } else {
                                this.inline_terminal = false;
                                this.selected_member = Some(key.clone());
                                cx.notify();
                            }
                        }))
                },
            ));

        let zoom_at = MapPoint {
            x: viewport.x * 0.5,
            y: viewport.y * 0.5,
        };
        let map = div().id("team-map").min_w_0().min_h_0().flex_1().overflow_hidden().bg(rgb(BG))
            .on_mouse_down(MouseButton::Middle, cx.listener(|this, event: &MouseDownEvent, _, _| {
                this.pan_at = Some(event.position);
            }))
            .on_mouse_up(MouseButton::Middle, cx.listener(|this, _, _, _| { this.pan_at = None; }))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(|this, _, _, _| { this.pan_at = None; }))
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Middle)
                    && let Some(previous) = this.pan_at.replace(event.position) {
                    this.camera.x -= f32::from(event.position.x - previous.x);
                    this.camera.y -= f32::from(event.position.y - previous.y);
                    cx.notify();
                }
            }))
            .on_scroll_wheel(cx.listener(move |this, event: &ScrollWheelEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(36.));
                if event.modifiers.control {
                    this.camera.zoom((f32::from(delta.y) * 0.0015).clamp(-0.12, 0.12), zoom_at);
                } else if event.modifiers.shift && delta.x == px(0.) {
                    this.camera.x -= f32::from(delta.y);
                } else {
                    this.camera.x -= f32::from(delta.x);
                    this.camera.y -= f32::from(delta.y);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .when(nodes.is_empty(), |view| view.child(empty("Your team starts here", "Open a real shell or coding CLI in this worktree, or import the saved team from an existing Lynx profile.")))
            .when(!nodes.is_empty(), |view| view.child(cards));
        let dock_panel = dock.then(|| {
            div()
                .when(wide, |panel| panel.w(px(465.)).border_l_1())
                .when(!wide, |panel| panel.h(px(dock_height)).border_t_1())
                .flex_shrink_0()
                .min_h_0()
                .flex()
                .flex_col()
                .border_color(rgb(BORDER))
                .bg(rgb(SURFACE))
                .child(
                    div()
                        .h(px(33.))
                        .px_2()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(section("EXPANDED TERMINAL"))
                        .child(div().flex_1())
                        .child(
                            button("undock-team", "Collapse", false).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.inline_terminal = false;
                                    cx.notify();
                                },
                            )),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(self.terminal(window, cx)),
                )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(40.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_1()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(section("TEAM MAP"))
                    .child(div().flex_1())
                    .when(wide && !nodes.is_empty(), |toolbar| {
                        toolbar.child(small("Middle-drag to pan"))
                    })
                    .when(self.worktree().is_some(), |toolbar| {
                        toolbar.child(self.open_actions(cx))
                    })
                    .child(button("zoom-out", "−", false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.camera.zoom(-0.1, zoom_at);
                            cx.notify();
                        },
                    )))
                    .child(small(format!("{:.0}%", zoom * 100.0)))
                    .child(button("zoom-in", "+", false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.camera.zoom(0.1, zoom_at);
                            cx.notify();
                        },
                    )))
                    .child(button("fit-map", "Fit", false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.camera = Camera::fit(extent, viewport);
                            cx.notify();
                        },
                    ))),
            )
            .child(
                div()
                    .min_h_0()
                    .flex_1()
                    .flex()
                    .when(!wide, |row| row.flex_col())
                    .child(map)
                    .when_some(dock_panel, |canvas, panel| canvas.child(panel))
                    .when_some(selected.filter(|_| inspect), |canvas, node| {
                        canvas.child(
                            div()
                                .w(px(207.))
                                .flex_shrink_0()
                                .p_3()
                                .bg(rgb(SURFACE))
                                .border_l_1()
                                .border_color(rgb(BORDER))
                                .child(section("SELECTION"))
                                .child(div().pt_2().child(node.name.clone()))
                                .child(div().pt_1().child(small(node.status.clone())))
                                .child(div().pt_3().text_color(rgb(MUTED)).child(
                                    "This role is a saved profile record, not a live process.",
                                )),
                        )
                    }),
            )
    }

    fn notes(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<&LegacyNote> = self
            .notes
            .iter()
            .filter(|note| Some(note.worktree.as_path()) == self.worktree())
            .collect();
        let chosen = items.get(self.selected_note);
        div().size_full().flex()
            .child(div().w(px(243.)).flex_shrink_0().p_3().bg(rgb(SURFACE)).border_r_1().border_color(rgb(BORDER)).flex().flex_col().gap_2()
                .child(section("NOTES")).child(small("Imported · read only"))
                .child(div().id("notes-list").flex_1().min_h_0().overflow_y_scroll()
                    .children(items.iter().enumerate().map(|(index,note)| {
                        button(("note", index), note.name.clone(), index==self.selected_note)
                            .on_click(cx.listener(move |this,_,_,cx| {this.selected_note=index;cx.notify();}))
                    }))))
            .child(div().flex_1().min_w_0().min_h_0().id("note-preview").overflow_y_scroll().p_4()
                .when(chosen.is_none(), |body| body.child(empty("No imported notes here", "Import a Lynx app.db snapshot to browse saved notes for this worktree.")))
                .when_some(chosen, |body,note|body
                    .child(div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).child(note.name.clone()))
                    .when(note.truncated, |body|body.child(small("Preview truncated at the import limit.")))
                    .child(div().mt_4().font_family(MONO).text_size(px(12.)).line_height(px(19.)).child(note.markdown.clone()))))
    }
}

pub fn run(repositories: Vec<PathBuf>, profile: Option<PathBuf>, terminal: bool) {
    Application::new().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1360.), px(820.)), cx);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let result = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(640.), px(480.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Lynx · GPUI Preview".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| {
                cx.new(move |cx| {
                    let mut desktop = Desktop::new(cx, terminal);
                    for repo in repositories {
                        desktop.add_repository(repo, cx);
                    }
                    if let Some(path) = profile {
                        desktop.import_profile(path, cx);
                    }
                    desktop
                })
            },
        );
        if let Err(error) = result {
            eprintln!("Cannot open Lynx GPUI window: {error:#}");
            cx.quit();
        }
    });
}
