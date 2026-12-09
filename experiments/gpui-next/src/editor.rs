//! Bounded native text editing. File I/O is separate from text shaping and the
//! original file is never replaced without checking the last observed bytes.
use std::{
    collections::VecDeque,
    fs::{File, Permissions},
    io::{Read, Write},
    ops::Range,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId,
    InspectorElementId, IntoElement, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, ScrollWheelEvent, ShapedLine, SharedString, Size, Style,
    TextRun, UTF16Selection, Window, div, fill, point, prelude::*, px, relative, rgb, size,
};
use lynx_gpui_next::workspace::checked_path;
use unicode_segmentation::UnicodeSegmentation;

const MAX_BYTES: usize = 128 * 1024;
const MAX_LINES: usize = 8_192;
const MAX_LINE_BYTES: usize = 8_192;
const MAX_HISTORY: usize = 24;
const LINE_PX: f32 = 22.;
const GUTTER_PX: f32 = 62.;

#[derive(Clone)]
struct Revision {
    root: PathBuf,
    relative: PathBuf,
    expected: String,
}

fn editable_path(root: &Path, relative: &Path) -> Result<PathBuf> {
    let resolved = checked_path(root, relative)?;
    ensure!(
        resolved == root.join(relative),
        "Cannot edit through a symbolic link"
    );
    Ok(resolved)
}

fn read_file(path: &Path) -> Result<(String, Permissions)> {
    let file = File::open(path).context("Open editor file")?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "This is not a regular file");
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_BYTES,
        "Native editor supports up to 128 KiB"
    );
    let content = String::from_utf8(bytes).context("File is not UTF-8")?;
    check_text(&content)?;
    Ok((content, metadata.permissions()))
}

fn check_text(text: &str) -> Result<()> {
    ensure!(
        text.len() <= MAX_BYTES,
        "Native editor supports up to 128 KiB"
    );
    ensure!(!text.contains('\0'), "Binary files cannot be edited");
    ensure!(
        text.split('\n').take(MAX_LINES + 1).count() <= MAX_LINES
            && text.split('\n').all(|line| line.len() <= MAX_LINE_BYTES),
        "Editor limit: 8,192 lines and 8 KiB per line"
    );
    Ok(())
}

impl Revision {
    fn open(root: &Path, relative: &Path) -> Result<Self> {
        let root = root.canonicalize().context("Resolve worktree")?;
        let path = editable_path(&root, relative)?;
        let (expected, _) = read_file(&path)?;
        Ok(Self {
            root,
            relative: relative.to_owned(),
            expected,
        })
    }

    fn save(&self, draft: &str) -> Result<()> {
        check_text(draft)?;
        let path = editable_path(&self.root, &self.relative)?;
        let (before, permissions) = read_file(&path)?;
        ensure!(
            before == self.expected,
            "File changed on disk. Your draft was kept."
        );
        let parent = path.parent().context("No containing directory")?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        temporary.as_file().set_permissions(permissions)?;
        temporary.write_all(draft.as_bytes())?;
        temporary.as_file().sync_all()?;
        // Check again after staging. Like other editors this is optimistic, not
        // a required lock against concurrent non-Lynx writers.
        ensure!(
            editable_path(&self.root, &self.relative)? == path
                && read_file(&path)?.0 == self.expected,
            "File changed on disk. Your draft was kept."
        );
        temporary
            .persist(&path)
            .context("Replace the editor file")?;
        Ok(())
    }
}

#[derive(Clone)]
struct Undo {
    text: String,
    caret: usize,
    anchor: usize,
}

struct Row {
    start: usize,
    end: usize,
    origin: Point<Pixels>,
    text: ShapedLine,
    number: ShapedLine,
}

pub struct FileEditor {
    focus: FocusHandle,
    relative: PathBuf,
    revision: Option<Revision>,
    text: String,
    lines: Vec<usize>,
    caret: usize,
    anchor: usize,
    marked: Option<Range<usize>>,
    undo: VecDeque<Undo>,
    redo: VecDeque<Undo>,
    rows: Vec<Row>,
    scroll: usize,
    horizontal: f32,
    follow_caret: bool,
    visible: usize,
    drag: bool,
    saving: bool,
    message: Option<String>,
}

impl FileEditor {
    pub fn open(root: &Path, relative: &Path, cx: &mut Context<Self>) -> Self {
        let (revision, text, message) = match Revision::open(root, relative) {
            Ok(revision) => {
                let text = revision.expected.clone();
                (Some(revision), text, None)
            }
            Err(error) => (None, String::new(), Some(error.to_string())),
        };
        let lines = line_starts(&text);
        Self {
            focus: cx.focus_handle(),
            relative: relative.to_owned(),
            revision,
            text,
            lines,
            caret: 0,
            anchor: 0,
            marked: None,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            rows: Vec::new(),
            scroll: 0,
            horizontal: 0.,
            follow_caret: true,
            visible: 12,
            drag: false,
            saving: false,
            message,
        }
    }

    pub fn relative(&self) -> &Path {
        &self.relative
    }

    pub fn is_dirty(&self) -> bool {
        self.saving
            || self
                .revision
                .as_ref()
                .is_some_and(|r| r.expected != self.text)
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn line_of(&self, offset: usize) -> usize {
        self.lines
            .partition_point(|&start| start <= offset)
            .saturating_sub(1)
    }

    fn line_text(&self, row: usize) -> Range<usize> {
        let start = self.lines[row];
        let end = self
            .lines
            .get(row + 1)
            .map_or(self.text.len(), |next| next - 1);
        let end = if end > start && self.text.as_bytes().get(end - 1) == Some(&b'\r') {
            end - 1
        } else {
            end
        };
        start..end
    }

    fn move_caret(&mut self, next: usize, extend: bool) {
        self.caret = next;
        if !extend {
            self.anchor = next;
        }
        self.marked = None;
        self.reveal_caret();
    }

    fn reveal_caret(&mut self) {
        self.follow_caret = true;
        let line = self.line_of(self.caret);
        if line < self.scroll {
            self.scroll = line;
        } else if line >= self.scroll + self.visible {
            self.scroll = line + 1 - self.visible;
        }
    }

    fn vertical(&self, delta: isize) -> usize {
        let from = self.line_of(self.caret);
        let from_text = self.line_text(from);
        let column = self.text[from_text.start..self.caret.min(from_text.end)]
            .graphemes(true)
            .count();
        let to = from.saturating_add_signed(delta).min(self.lines.len() - 1);
        let to_text = self.line_text(to);
        self.text[to_text.clone()]
            .grapheme_indices(true)
            .nth(column)
            .map_or(to_text.end, |(offset, _)| to_text.start + offset)
    }

    fn snapshot(&self) -> Undo {
        Undo {
            text: self.text.clone(),
            caret: self.caret,
            anchor: self.anchor,
        }
    }

    fn push_undo(&mut self) {
        if self.undo.len() >= MAX_HISTORY {
            self.undo.pop_front();
        }
        self.undo.push_back(self.snapshot());
        self.redo.clear();
    }

    fn history(&mut self, redo: bool) {
        let current = self.snapshot();
        let previous = if redo {
            let value = self.redo.pop_back();
            if value.is_some() {
                self.undo.push_back(current);
            }
            value
        } else {
            let value = self.undo.pop_back();
            if value.is_some() {
                self.redo.push_back(current);
            }
            value
        };
        if let Some(previous) = previous {
            self.lines = line_starts(&previous.text);
            self.text = previous.text;
            self.rows.clear();
            self.caret = previous.caret;
            self.anchor = previous.anchor;
            self.marked = None;
            self.reveal_caret();
        }
    }

    fn replace(&mut self, range: Range<usize>, input: &str, history: bool) -> bool {
        if self.revision.is_none() {
            return false;
        }
        if self.text.len() - range.len() + input.len() > MAX_BYTES {
            self.message = Some("Native editor supports up to 128 KiB".to_owned());
            return false;
        }
        let mut next = self.text.clone();
        next.replace_range(range.clone(), input);
        if let Err(error) = check_text(&next) {
            self.message = Some(error.to_string());
            return false;
        }
        if history {
            self.push_undo();
        }
        self.text = next;
        self.rows.clear();
        self.lines = line_starts(&self.text);
        self.move_caret(range.start + input.len(), false);
        self.message = None;
        true
    }

    fn wanted_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| {
                let start = from_utf16(&self.text, range.start);
                let end = from_utf16(&self.text, range.end);
                start.min(end)..start.max(end)
            })
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection())
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(revision) = self.revision.clone() else {
            return;
        };
        if self.saving || self.text == revision.expected || self.marked.is_some() {
            return;
        }
        let draft = self.text.clone();
        self.saving = true;
        self.message = Some("Saving…".into());
        let job = cx
            .background_executor()
            .spawn(async move { revision.save(&draft).map(|()| draft) });
        cx.spawn(async move |editor, cx| {
            let outcome = job.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.saving = false;
                editor.message = Some(match outcome {
                    Ok(draft) => {
                        if let Some(rev) = editor.revision.as_mut() {
                            rev.expected = draft;
                        }
                        "Saved".into()
                    }
                    Err(error) => error.to_string(),
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || self.revision.is_none() {
            return;
        }
        let key = ev.keystroke.key.as_str();
        let extend = ev.keystroke.modifiers.shift;
        if ev.keystroke.modifiers.secondary() {
            match key {
                "s" => self.save(cx),
                "a" => {
                    self.anchor = 0;
                    self.caret = self.text.len();
                    self.reveal_caret();
                }
                "c" | "x" => {
                    let range = self.selection();
                    if !range.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            self.text[range.clone()].to_owned(),
                        ));
                        if key == "x" {
                            self.replace(range, "", true);
                        }
                    }
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.replace(self.selection(), &text, true);
                    }
                }
                "z" => self.history(extend),
                "y" => self.history(true),
                _ => return,
            }
        } else {
            let selection = self.selection();
            let line = self.line_text(self.line_of(self.caret));
            let offset = self.caret;
            let previous = || previous_grapheme(&self.text, offset);
            let next = || next_grapheme(&self.text, offset);
            match key {
                "left" => self.move_caret(
                    if !extend && !selection.is_empty() {
                        selection.start
                    } else {
                        previous()
                    },
                    extend,
                ),
                "right" => self.move_caret(
                    if !extend && !selection.is_empty() {
                        selection.end
                    } else {
                        next()
                    },
                    extend,
                ),
                "up" => self.move_caret(self.vertical(-1), extend),
                "down" => self.move_caret(self.vertical(1), extend),
                "pageup" => self.move_caret(self.vertical(-(self.visible as isize)), extend),
                "pagedown" => self.move_caret(self.vertical(self.visible as isize), extend),
                "home" => self.move_caret(line.start, extend),
                "end" => self.move_caret(line.end, extend),
                "backspace" => {
                    let range = if selection.is_empty() {
                        previous()..offset
                    } else {
                        selection
                    };
                    if !range.is_empty() {
                        self.replace(range, "", true);
                    }
                }
                "delete" => {
                    let range = if selection.is_empty() {
                        offset..next()
                    } else {
                        selection
                    };
                    if !range.is_empty() {
                        self.replace(range, "", true);
                    }
                }
                "enter" => {
                    let ending = if self.text.contains("\r\n") {
                        "\r\n"
                    } else {
                        "\n"
                    };
                    self.replace(selection, ending, true);
                }
                "tab" if !extend => {
                    self.replace(selection, "    ", true);
                }
                // Printable keys and IME go through EntityInputHandler, not a second insertion path.
                _ => return,
            }
        }
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
    }

    fn on_scroll(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let pixels = event.delta.pixel_delta(px(LINE_PX));
        let y = f32::from(pixels.y);
        let x = f32::from(pixels.x);
        let delta = if event.modifiers.shift {
            0
        } else {
            (y / LINE_PX).round() as isize
        };
        let horizontal = if event.modifiers.shift { x + y } else { x };
        if delta != 0 || horizontal != 0. {
            self.follow_caret = false;
            self.horizontal = (self.horizontal - horizontal).max(0.);
            self.scroll = self
                .scroll
                .saturating_add_signed(-delta)
                .min(self.lines.len().saturating_sub(self.visible));
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn offset_at(&self, point: Point<Pixels>) -> Option<usize> {
        let row = self
            .rows
            .iter()
            .find(|row| point.y < row.origin.y + px(LINE_PX))
            .or_else(|| self.rows.last())?;
        if point.x < row.origin.x + px(self.horizontal) {
            return Some(row.start);
        }
        let offset = row.text.closest_index_for_x(point.x - row.origin.x);
        let absolute = (row.start + offset).min(row.end);
        let mut clamped = absolute;
        while clamped > row.start && !self.text.is_char_boundary(clamped) {
            clamped -= 1;
        }
        Some(clamped)
    }

    fn on_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        if let Some(next) = self.offset_at(event.position) {
            self.move_caret(next, event.modifiers.shift);
            self.drag = true;
            cx.notify();
        }
    }

    fn on_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag
            && let Some(next) = self.offset_at(event.position)
        {
            self.move_caret(next, true);
            cx.notify();
        }
    }
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(p, _)| p + 1))
        .collect()
}

fn previous_grapheme(text: &str, at: usize) -> usize {
    text.grapheme_indices(true)
        .rev()
        .find_map(|(p, _)| (p < at).then_some(p))
        .unwrap_or(0)
}

fn next_grapheme(text: &str, at: usize) -> usize {
    text.grapheme_indices(true)
        .find_map(|(p, _)| (p > at).then_some(p))
        .unwrap_or(text.len())
}

fn from_utf16(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (i, ch) in text.char_indices() {
        if units + ch.len_utf16() > offset {
            return i;
        }
        units += ch.len_utf16();
    }
    text.len()
}

fn to_utf16(text: &str, offset: usize) -> usize {
    text[..offset].encode_utf16().count()
}

impl EntityInputHandler for FileEditor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let start = from_utf16(&self.text, range.start);
        let end = from_utf16(&self.text, range.end);
        *actual = Some(to_utf16(&self.text, start)..to_utf16(&self.text, end));
        self.text.get(start..end).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if self.revision.is_none() {
            return None;
        }
        let range = self.selection();
        Some(UTF16Selection {
            range: to_utf16(&self.text, range.start)..to_utf16(&self.text, range.end),
            reversed: self.caret < self.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|r| to_utf16(&self.text, r.start)..to_utf16(&self.text, r.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.wanted_range(range);
        self.replace(range, text, self.marked.is_none());
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.wanted_range(range);
        let base = range.start;
        if self.replace(range, text, self.marked.is_none()) && !text.is_empty() {
            self.marked = Some(base..base + text.len());
            if let Some(selected) = selection {
                self.anchor = base + from_utf16(text, selected.start);
                self.caret = base + from_utf16(text, selected.end);
            }
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let offset = from_utf16(&self.text, range.start);
        let row = self
            .rows
            .iter()
            .find(|row| offset >= row.start && offset <= row.end)?;
        let end = from_utf16(&self.text, range.end).clamp(row.start, row.end);
        let x = row.text.x_for_index(offset - row.start);
        let other = row.text.x_for_index(end - row.start);
        Some(Bounds::new(
            point(row.origin.x + x.min(other), row.origin.y),
            size((other - x).abs().max(px(1.)), px(LINE_PX)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.offset_at(point)
            .map(|index| to_utf16(&self.text, index))
    }
}

impl Focusable for FileEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for FileEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let location = self.relative.display().to_string();
        let writable = self.revision.is_some();
        let dirty = self.is_dirty() && !self.saving;
        let label = self.message.clone().unwrap_or_else(|| {
            if dirty {
                "Unsaved changes".into()
            } else {
                "UTF-8".into()
            }
        });
        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(0x121212))
            .text_color(rgb(0xe2e3e9))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(
                div()
                    .h(px(38.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(0x2b2b2b))
                    .child(div().min_w_0().truncate().text_sm().child(location))
                    .when(writable, |header| {
                        header.child(
                            div()
                                .id("editor-save")
                                .flex_none()
                                .rounded_md()
                                .px_2()
                                .py_1()
                                .text_xs()
                                .bg(rgb(0x292a30))
                                .text_color(rgb(if dirty { 0xfba25e } else { 0x9ca2af }))
                                .when(dirty, |button| {
                                    button
                                        .cursor_pointer()
                                        .on_click(cx.listener(|editor, _, _, cx| editor.save(cx)))
                                })
                                .child("Save"),
                        )
                    }),
            )
            .when(writable, |body| {
                body.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_hidden()
                        .cursor(CursorStyle::IBeam)
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
                        .on_mouse_move(cx.listener(Self::on_move))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|editor, _, _, _| editor.drag = false),
                        )
                        .on_mouse_up_out(
                            MouseButton::Left,
                            cx.listener(|editor, _, _, _| editor.drag = false),
                        )
                        .on_scroll_wheel(cx.listener(Self::on_scroll))
                        .child(EditorRows {
                            editor: cx.entity(),
                        }),
                )
            })
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .border_t_1()
                    .border_color(rgb(0x2b2b2b))
                    .text_color(rgb(if dirty || !writable {
                        0xfba25e
                    } else {
                        0x989eae
                    }))
                    .child(label),
            )
    }
}

struct EditorRows {
    editor: Entity<FileEditor>,
}

impl IntoElement for EditorRows {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for EditorRows {
    type RequestLayoutState = ();
    type PrepaintState = (usize, usize, Vec<Row>, f32);

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size = Size {
            width: relative(1.).into(),
            height: relative(1.).into(),
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let editor = self.editor.read(cx);
        let visible = ((f32::from(bounds.size.height) / LINE_PX).floor() as usize).max(1);
        let scroll = editor
            .scroll
            .min(editor.lines.len().saturating_sub(visible));
        let first = scroll;
        let font = gpui::font("DejaVu Sans Mono");
        let run = |len, tone| TextRun {
            len,
            font: font.clone(),
            color: rgb(tone).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mut rows: Vec<_> = (first..(first + visible + 1).min(editor.lines.len()))
            .enumerate()
            .map(|(y, row)| {
                let range = editor.line_text(row);
                let line: SharedString = editor.text[range.clone()].to_owned().into();
                let count: SharedString = (row + 1).to_string().into();
                let coderun = [run(line.len(), 0xe1e2e8)];
                let numberrun = [run(count.len(), 0x8d92a0)];
                Row {
                    start: range.start,
                    end: range.end,
                    origin: point(
                        bounds.left() + px(GUTTER_PX),
                        bounds.top() + px(y as f32 * LINE_PX),
                    ),
                    text: window
                        .text_system()
                        .shape_line(line, px(13.), &coderun, None),
                    number: window
                        .text_system()
                        .shape_line(count, px(12.), &numberrun, None),
                }
            })
            .collect();
        let available = (f32::from(bounds.size.width) - GUTTER_PX - 10.).max(20.);
        let longest = rows
            .iter()
            .map(|r| f32::from(r.text.width))
            .fold(0., f32::max);
        let limit = (longest - available).max(0.);
        let mut horizontal = editor.horizontal.min(limit);
        if editor.follow_caret
            && let Some(row) = rows.get(editor.line_of(editor.caret).saturating_sub(first))
        {
            let caret = editor.caret.clamp(row.start, row.end);
            let caret_x = f32::from(row.text.x_for_index(caret - row.start));
            if caret_x < horizontal {
                horizontal = caret_x;
            }
            if caret_x > horizontal + available {
                horizontal = caret_x - available;
            }
        }
        for row in &mut rows {
            row.origin.x -= px(horizontal);
        }
        (scroll, visible, rows, horizontal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let editor = self.editor.read(cx);
        let focus = editor.focus.clone();
        let range = editor.selection();
        let caret = editor.caret;
        let caret_line = editor.line_of(caret);
        let marked = editor.marked.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (i, row) in state.2.iter().enumerate() {
                if state.0 + i == caret_line {
                    let area = Bounds::new(
                        point(bounds.left(), row.origin.y),
                        size(bounds.size.width, px(LINE_PX)),
                    );
                    window.paint_quad(fill(area, rgb(0x202125)));
                }
                let gutter_edge = bounds.left() + px(GUTTER_PX - 4.);
                let text_bounds = Bounds::new(
                    point(gutter_edge, bounds.top()),
                    size(
                        (bounds.right() - gutter_edge).max(px(0.)),
                        bounds.size.height,
                    ),
                );
                window.with_content_mask(
                    Some(ContentMask {
                        bounds: text_bounds,
                    }),
                    |window| {
                        let selected_start = row.start.max(range.start);
                        let selected_end = row.end.min(range.end);
                        if selected_start < selected_end {
                            let x = row.text.x_for_index(selected_start - row.start);
                            let end = row.text.x_for_index(selected_end - row.start);
                            let area = Bounds::new(
                                point(row.origin.x + x.min(end), row.origin.y),
                                size((end - x).abs().max(px(1.)), px(LINE_PX)),
                            );
                            window.paint_quad(fill(area, rgb(0x493423)));
                        }
                        let _ = row.text.paint(row.origin, px(LINE_PX), window, cx);
                        if let Some(marked) = &marked {
                            let start = row.start.max(marked.start);
                            let end = row.end.min(marked.end);
                            if start < end {
                                let x = row.text.x_for_index(start - row.start);
                                let until = row.text.x_for_index(end - row.start);
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(
                                            row.origin.x + x.min(until),
                                            row.origin.y + px(LINE_PX - 2.),
                                        ),
                                        size((until - x).abs().max(px(1.)), px(1.)),
                                    ),
                                    rgb(0xfba25e),
                                ));
                            }
                        }
                        if range.is_empty() && focus.is_focused(window) && state.0 + i == caret_line
                        {
                            let x = row
                                .text
                                .x_for_index(caret.clamp(row.start, row.end) - row.start);
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(row.origin.x + x, row.origin.y + px(3.)),
                                    size(px(1.5), px(LINE_PX - 6.)),
                                ),
                                rgb(0xfba25e),
                            ));
                        }
                    },
                );
                let number = point(bounds.left() + px(15.), row.origin.y);
                let _ = row.number.paint(number, px(LINE_PX), window, cx);
            }
        });
        self.editor.update(cx, |editor, _| {
            editor.scroll = state.0;
            editor.visible = state.1;
            editor.rows = std::mem::take(&mut state.2);
            editor.horizontal = state.3;
            editor.follow_caret = false;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn save_preserves_exact_bytes_and_rejects_stale_drafts() {
        let root = tempfile::tempdir().unwrap();
        let rel = Path::new("main.rs");
        let p = root.path().join(rel);
        fs::write(&p, "olá\r\n").unwrap();
        let a = Revision::open(root.path(), rel).unwrap();
        let b = Revision::open(root.path(), rel).unwrap();
        a.save("olá mundo\r\n").unwrap();
        assert!(b.save("stale\n").is_err());
        assert_eq!(fs::read(&p).unwrap(), "olá mundo\r\n".as_bytes());
    }

    #[test]
    fn file_must_be_existing_regular_bounded_utf8_within_root() {
        let root = tempfile::tempdir().unwrap();
        assert!(Revision::open(root.path(), Path::new("new")).is_err());
        assert!(Revision::open(root.path(), Path::new("../file")).is_err());
        fs::write(root.path().join("bad"), [0xef, 0x00]).unwrap();
        assert!(Revision::open(root.path(), Path::new("bad")).is_err());
        fs::write(root.path().join("large"), vec![b'X'; MAX_BYTES + 1]).unwrap();
        assert!(Revision::open(root.path(), Path::new("large")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlink_and_retains_execute_bit() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir().unwrap();
        let rel = Path::new("runner");
        let p = root.path().join(rel);
        fs::write(&p, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&p, Permissions::from_mode(0o755)).unwrap();
        symlink(&p, root.path().join("alias")).unwrap();
        assert!(Revision::open(root.path(), Path::new("alias")).is_err());
        Revision::open(root.path(), rel)
            .unwrap()
            .save("#!/bin/sh\nexit 0\n")
            .unwrap();
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }

    #[test]
    fn multiline_utf16_and_grapheme_offsets_remain_valid() {
        let data = "a\r\n🦊e\u{301}\n";
        assert_eq!(line_starts(data), vec![0, 3, data.len()]);
        let e = next_grapheme(data, 3);
        assert_eq!(&data[3..e], "🦊");
        let after = next_grapheme(data, e);
        assert_eq!(&data[e..after], "e\u{301}");
        assert_eq!(previous_grapheme(data, after), e);
        assert_eq!(from_utf16(data, 4), 3);
        assert_eq!(from_utf16(data, 5), e);
        assert_eq!(to_utf16(data, e), 5);
    }
}
