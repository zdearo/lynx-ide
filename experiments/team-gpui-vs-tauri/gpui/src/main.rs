use gpui::prelude::*;
use gpui::*;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

const HEAD: f32 = 48.;
const FOOT: f32 = 25.;
const SIDE: f32 = 200.;
const DRAWER: f32 = 330.;
const GRID_COLS: usize = 10;
const CARD_WIDTH: f32 = 232.;
const CARD_HEIGHT: f32 = 124.;
const PITCH_X: f32 = 250.;
const PITCH_Y: f32 = 140.;
const CHROME: u32 = 0x171a22;
const FIELD: u32 = 0x111318;
const LINE: u32 = 0x2a303d;
const WHITE: u32 = 0xe6e9f0;
const MUTED: u32 = 0x9aa6bd;
const GREEN: u32 = 0x78d6a7;
const ACCENT: u32 = 0xa491ff;
const TERM_COLS: u16 = 80;
const TERM_ROWS: u16 = 18;
const SCROLLBACK: usize = 120;
const MONO: &str = "DejaVu Sans Mono";

#[derive(Deserialize)]
struct Config {
    count: usize,
    rate: f64,
}
#[derive(Deserialize)]
struct Row {
    id: usize,
    text: String,
    status: String,
}
#[derive(Deserialize)]
struct Feed {
    seq: u64,
    rows: Vec<Row>,
    #[serde(default)]
    lost: u64,
}
#[derive(Serialize)]
struct Command {
    id: usize,
    text: String,
}
#[derive(Serialize)]
struct Metrics {
    engine: &'static str,
    frames: usize,
    elapsed_ms: f64,
    frame_ms: Vec<f64>,
    rows: u64,
    bytes: u64,
    seq_start: u64,
    seq_end: u64,
    count: usize,
    ever_seen_terminals: usize,
    input_probes: usize,
    frames_over_50ms: usize,
    visible_min: usize,
    visible_max: usize,
    echo_ms: Vec<f64>,
    lost: u64,
}
enum Net {
    Feed(Feed),
    Connected(bool),
}

fn request(addr: SocketAddr, method: &str, path: &str, body: &[u8]) -> io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(400))?;
    stream.set_read_timeout(Some(Duration::from_millis(600)))?;
    stream.set_write_timeout(Some(Duration::from_millis(400)))?;
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    let mut buf = Vec::new();
    stream.take(16 * 1024 * 1024).read_to_end(&mut buf)?;
    let end = buf
        .windows(4)
        .position(|s| s == b"\r\n\r\n")
        .ok_or_else(|| io::Error::other("No HTTP header"))?;
    if !buf.starts_with(b"HTTP/1.0 200")
        && !buf.starts_with(b"HTTP/1.1 200")
        && !buf.starts_with(b"HTTP/1.0 204")
        && !buf.starts_with(b"HTTP/1.1 204")
    {
        return Err(io::Error::other("Unexpected HTTP status"));
    }
    Ok(buf.split_off(end + 4))
}

fn listen(addr: SocketAddr, events: mpsc::SyncSender<Net>, commands: Receiver<Command>) {
    let mut seq = 0;
    let mut connected = false;
    loop {
        let begin = Instant::now();
        for cmd in commands.try_iter().take(32) {
            if let Ok(buf) = serde_json::to_vec(&cmd) {
                let _ = request(addr, "POST", "/input", &buf);
            }
        }
        let next = request(addr, "GET", &format!("/feed?after={seq}"), &[])
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Feed>(&bytes).ok());
        let online = next.is_some();
        if online != connected {
            connected = online;
            if events.send(Net::Connected(online)).is_err() {
                return;
            }
        }
        if let Some(feed) = next {
            let changes = feed.seq != seq || !feed.rows.is_empty();
            seq = feed.seq;
            if changes && events.send(Net::Feed(feed)).is_err() {
                return;
            }
        }
        let step = Duration::from_millis(if connected { 50 } else { 250 });
        thread::sleep(step.saturating_sub(begin.elapsed()));
    }
}

struct Terminal {
    emulator: vt100::Parser,
    status: &'static str,
    preview: [SharedString; 3],
    x: f32,
    y: f32,
    touched: bool,
    ever_seen: bool,
}
impl Terminal {
    fn new(id: usize) -> Self {
        Self {
            emulator: vt100::Parser::new(TERM_ROWS, TERM_COLS, SCROLLBACK),
            status: "waiting",
            preview: ["Waiting for output".into(), "".into(), "".into()],
            x: (id % GRID_COLS) as f32 * PITCH_X,
            y: (id / GRID_COLS) as f32 * PITCH_Y,
            touched: false,
            ever_seen: false,
        }
    }

    fn update(&mut self, row: &Row) {
        self.emulator.process(row.text.as_bytes());
        self.status = match row.status.as_str() {
            "running" => "running",
            "done" => "done",
            "blocked" => "blocked",
            _ => "waiting",
        };
        self.touched = true;
        self.ever_seen = true;
    }

    fn refresh_preview(&mut self) {
        if !self.touched {
            return;
        }
        let screen = self.emulator.screen();
        let row = screen.cursor_position().0;
        let from = if row >= 2 { row - 2 } else { 0 };
        for (i, line) in screen
            .rows(0, TERM_COLS)
            .skip(from as usize)
            .take(3)
            .enumerate()
        {
            self.preview[i] = line.into();
        }
        self.touched = false;
    }
}

#[derive(Clone, Copy)]
enum Drag {
    Pan,
    Card(usize),
}

struct Trial {
    started: Instant,
    last_frame: Instant,
    frame_ms: Vec<f64>,
    rows: u64,
    bytes: u64,
    seq: u64,
    last_echo: usize,
    visible_min: usize,
    visible_max: usize,
    echo_ms: Vec<f64>,
    lost: u64,
}

struct Team {
    terms: Vec<Terminal>,
    focus: FocusHandle,
    rx: Receiver<Net>,
    tx: Sender<Command>,
    rate: f64,
    connected: bool,
    zoom: f32,
    pan: (f32, f32),
    selected: usize,
    drawer: bool,
    drag: Option<(Drag, Point<Pixels>)>,
    seq: u64,
    rows: u64,
    bytes: u64,
    lost: u64,
    trial: Option<Trial>,
    auto_fit: bool,
    scrollback: usize,
    note: Option<String>,
    note_edit: bool,
    input_echo: Option<(Instant, usize, String)>,
}

impl Team {
    fn size(window: &Window, drawer: bool) -> (f32, f32) {
        let size = window.viewport_size();
        (
            (f32::from(size.width) - SIDE).max(1.),
            (f32::from(size.height) - HEAD - FOOT - if drawer { DRAWER } else { 0. }).max(1.),
        )
    }

    fn fit(&mut self, window: &Window) {
        let (w, h) = Self::size(window, self.drawer);
        let min_x = self.terms.iter().map(|t| t.x).fold(f32::INFINITY, f32::min);
        let min_y = self.terms.iter().map(|t| t.y).fold(f32::INFINITY, f32::min);
        let world_w = self
            .terms
            .iter()
            .map(|t| t.x)
            .fold(f32::NEG_INFINITY, f32::max)
            + CARD_WIDTH
            - min_x;
        let world_h = self
            .terms
            .iter()
            .map(|t| t.y)
            .fold(f32::NEG_INFINITY, f32::max)
            + CARD_HEIGHT
            - min_y;
        self.zoom = ((w - 42.) / world_w)
            .min((h - 42.) / world_h)
            .clamp(0.12, 1.0);
        self.pan = (
            (w - world_w * self.zoom) / 2. - min_x * self.zoom,
            (h - world_h * self.zoom) / 2. - min_y * self.zoom,
        );
    }

    fn drain(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        // Poll a bounded amount in a tick to keep input processing interactive.
        for msg in self.rx.try_iter().take(8) {
            match msg {
                Net::Connected(connected) => {
                    self.connected = connected;
                    changed = true;
                }
                Net::Feed(feed) => {
                    self.seq = feed.seq;
                    self.lost += feed.lost;
                    for row in feed.rows {
                        let Some(terminal) = self.terms.get_mut(row.id) else {
                            continue;
                        };
                        self.rows += 1;
                        self.bytes += row.text.len() as u64;
                        if let Some((start, id, marker)) = &self.input_echo {
                            if *id == row.id && row.text.contains(marker) {
                                let ms = start.elapsed().as_secs_f64() * 1000.;
                                println!("POC_INPUT_ECHO {ms}");
                                if let Some(trial) = self.trial.as_mut() {
                                    trial.echo_ms.push(ms);
                                }
                                self.input_echo = None;
                            }
                        }
                        terminal.update(&row);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            cx.notify();
        }
    }

    fn button(
        label: String,
        id: &'static str,
        cb: impl Fn(&mut Team, &mut Window) + 'static,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .cursor_pointer()
            .px_3()
            .py_1()
            .text_size(px(12.))
            .rounded_md()
            .bg(rgb(0x232837))
            .border_1()
            .border_color(rgb(LINE))
            .hover(|s| s.bg(rgb(0x34354e)))
            .on_click(cx.listener(move |this, _, window, cx| {
                cb(this, window);
                cx.notify();
            }))
            .child(label)
    }

    fn use_terminal(&mut self, id: usize, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = id;
        self.scrollback = 0;
        self.drawer |= open;
        self.note_edit = false;
        window.focus(&self.focus);
        cx.notify();
    }

    fn zoom_at(&mut self, x: f32, y: f32, factor: f32) {
        let zoom = (self.zoom * factor).clamp(0.12, 2.8);
        self.pan = (
            x - (x - self.pan.0) * zoom / self.zoom,
            y - (y - self.pan.1) * zoom / self.zoom,
        );
        self.zoom = zoom;
        self.auto_fit = false;
    }

    fn send_input(&mut self, text: String) {
        if text.contains("LYNX_ECHO") || text.starts_with("lynx-poc-echo-") {
            self.input_echo = Some((Instant::now(), self.selected, text.trim_end().to_owned()));
        }
        let _ = self.tx.send(Command {
            id: self.selected,
            text,
        });
    }

    fn start_trial(&mut self) {
        if self.trial.is_some() {
            return;
        }
        let now = Instant::now();
        self.trial = Some(Trial {
            started: now,
            last_frame: now,
            frame_ms: Vec::with_capacity(1200),
            rows: self.rows,
            bytes: self.bytes,
            seq: self.seq,
            last_echo: 0,
            visible_min: usize::MAX,
            visible_max: 0,
            echo_ms: Vec::new(),
            lost: self.lost,
        });
        self.note_edit = false;
        self.note = None;
        self.drawer = false;
        self.auto_fit = false;
        self.drag = None;
        self.input_echo = None;
        for (id, t) in self.terms.iter_mut().enumerate() {
            t.x = (id % GRID_COLS) as f32 * PITCH_X;
            t.y = (id / GRID_COLS) as f32 * PITCH_Y;
        }
    }

    fn render_trial(&mut self, window: &Window) {
        let Some(mut trial) = self.trial.take() else {
            return;
        };
        let now = Instant::now();
        let elapsed = (now - trial.started).as_secs_f64();
        trial
            .frame_ms
            .push((now - trial.last_frame).as_secs_f64() * 1000.);
        trial.last_frame = now;
        if elapsed >= 12. {
            let metrics = Metrics {
                engine: "gpui",
                frames: trial.frame_ms.len(),
                frames_over_50ms: trial.frame_ms.iter().filter(|&&ms| ms > 50.).count(),
                frame_ms: trial.frame_ms,
                elapsed_ms: elapsed * 1000.,
                rows: self.rows - trial.rows,
                bytes: self.bytes - trial.bytes,
                seq_start: trial.seq,
                seq_end: self.seq,
                visible_min: trial.visible_min,
                visible_max: trial.visible_max,
                count: self.terms.len(),
                ever_seen_terminals: self.terms.iter().filter(|t| t.ever_seen).count(),
                input_probes: trial.last_echo,
                echo_ms: trial.echo_ms,
                lost: self.lost - trial.lost,
            };
            println!("POC_METRICS {}", serde_json::to_string(&metrics).unwrap());
            self.drawer = false;
            self.auto_fit = true;
            return;
        }
        if (4. ..8.).contains(&elapsed) {
            self.drawer = true;
            self.selected = (((elapsed - 4.) / 0.3) as usize * 7) % self.terms.len();
            self.scrollback = 0;
            let echo_at = [4.4, 5.4, 6.4, 7.4];
            if trial.last_echo < echo_at.len() && elapsed >= echo_at[trial.last_echo] {
                self.send_input(format!("lynx-poc-echo-gpui-{}\r", trial.last_echo));
                trial.last_echo += 1;
            }
            self.fit(window);
        } else {
            self.drawer = false;
            self.fit(window);
            let (w, h) = Self::size(window, false);
            let phase = elapsed % 4.;
            self.zoom_at(
                w * 0.5,
                h * 0.5,
                1.075 + 0.125 * (phase * std::f64::consts::PI / 2.).sin() as f32,
            );
            self.pan.0 += 28. * (phase * std::f64::consts::PI).sin() as f32;
            self.pan.1 += 20. * (phase * std::f64::consts::PI).cos() as f32;
        }
        self.trial = Some(trial);
        window.request_animation_frame();
    }

    fn keyboard(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        match key {
            "f9" => self.start_trial(),
            "escape" => {
                if self.note_edit {
                    self.note_edit = false;
                } else {
                    self.drawer = false;
                }
            }
            _ if self.note_edit => {
                let line = self.note.get_or_insert_with(String::new);
                if key == "backspace" {
                    line.pop();
                } else if key == "enter" {
                    self.note_edit = false;
                } else if line.len() < 240 {
                    if let Some(text) = &e.keystroke.key_char {
                        line.push_str(text);
                    }
                }
            }
            _ if key == "f" && !self.drawer => {
                self.auto_fit = true;
            }
            _ if key == "enter" && !self.drawer => {
                self.drawer = true;
            }
            _ if self.drawer => {
                let mods = &e.keystroke.modifiers;
                let mapped = if mods.secondary() && mods.shift && key == "v" {
                    cx.read_from_clipboard().and_then(|x| x.text())
                } else if mods.control && key.len() == 1 && key.as_bytes()[0].is_ascii_lowercase() {
                    Some(((key.as_bytes()[0] - b'a' + 1) as char).to_string())
                } else {
                    match key {
                        "enter" => Some("\r".into()),
                        "backspace" => Some("\u{7f}".into()),
                        "tab" => Some("\t".into()),
                        "up" => Some("\u{1b}[A".into()),
                        "down" => Some("\u{1b}[B".into()),
                        "right" => Some("\u{1b}[C".into()),
                        "left" => Some("\u{1b}[D".into()),
                        _ => e.keystroke.key_char.clone(),
                    }
                };
                if let Some(text) = mapped {
                    self.send_input(text);
                }
            }
            _ => {}
        }
        cx.notify();
    }
}

impl Render for Team {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_trial(window);
        if self.auto_fit {
            self.fit(window);
        }
        let (width, height) = Self::size(window, self.drawer);
        let (pan_x, pan_y) = self.pan;
        let zoom = self.zoom;
        let active = self.terms.iter().filter(|t| t.status == "running").count();
        let toolbar = div()
            .w_full()
            .h(px(HEAD))
            .flex_shrink_0()
            .px_4()
            .flex()
            .items_center()
            .justify_between()
            .bg(rgb(CHROME))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(16.))
                            .child("Lynx / Team"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .child("GPUI · same Team POC"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Self::button(
                        "−".into(),
                        "zoom-out",
                        |s, w| {
                            let (x, y) = Self::size(w, s.drawer);
                            s.zoom_at(x / 2., y / 2., 0.83);
                        },
                        cx,
                    ))
                    .child(Self::button(
                        "+".into(),
                        "zoom-in",
                        |s, w| {
                            let (x, y) = Self::size(w, s.drawer);
                            s.zoom_at(x / 2., y / 2., 1.2);
                        },
                        cx,
                    ))
                    .child(Self::button(
                        "Terminal".into(),
                        "toggle-terminal",
                        |s, w| {
                            s.drawer = !s.drawer;
                            w.focus(&s.focus);
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(if self.connected { GREEN } else { 0xf5bb72 }))
                            .child(format!(
                                "{} · {} sessions · {active} active · {} chunks/s configured",
                                if self.connected { "LIVE" } else { "OFFLINE" },
                                self.terms.len(),
                                self.rate
                            )),
                    )
                    .child(Self::button(
                        "Fit".into(),
                        "fit",
                        |s, w| {
                            s.auto_fit = true;
                            s.fit(w);
                        },
                        cx,
                    ))
                    .child(Self::button(
                        "Reset".into(),
                        "reset",
                        |s, w| {
                            for (id, t) in s.terms.iter_mut().enumerate() {
                                t.x = (id % GRID_COLS) as f32 * PITCH_X;
                                t.y = (id / GRID_COLS) as f32 * PITCH_Y;
                            }
                            s.auto_fit = true;
                            s.fit(w);
                        },
                        cx,
                    ))
                    .child(Self::button(
                        "+ Note".into(),
                        "add-note",
                        |s, w| {
                            s.note = Some(String::new());
                            s.note_edit = true;
                            w.focus(&s.focus);
                        },
                        cx,
                    ))
                    .child(Self::button(
                        "F9 Stress".into(),
                        "stress",
                        |s, w| {
                            s.start_trial();
                            w.focus(&s.focus);
                        },
                        cx,
                    )),
            );

        let sidebar = div()
            .id("agent-list")
            .w(px(SIDE))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scroll()
            .bg(rgb(CHROME))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .px_3()
                    .py_3()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child("TEAM SESSION / AGENTS"),
            )
            .children(self.terms.iter().enumerate().map(|(id, t)| {
                let color = status_color(t.status);
                div()
                    .id(("agent", id))
                    .h(px(28.))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(id == self.selected, |x| x.bg(rgb(0x34304d)))
                    .hover(|x| x.bg(rgb(0x282d41)))
                    .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                        s.use_terminal(id, e.click_count() > 1, w, cx);
                        if e.click_count() == 1 {
                            let (x, y) = Self::size(w, s.drawer);
                            s.zoom = s.zoom.max(0.85);
                            s.pan = (
                                x / 2. - (s.terms[id].x + CARD_WIDTH / 2.) * s.zoom,
                                y / 2. - (s.terms[id].y + CARD_HEIGHT / 2.) * s.zoom,
                            );
                            s.auto_fit = false;
                        }
                    }))
                    .child(format!("Agent {:03}", id + 1))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(color))
                            .child(t.status),
                    )
            }));

        let mut graph = div()
            .id("team-canvas")
            .relative()
            .flex_1()
            .w_full()
            .overflow_hidden()
            .bg(rgb(FIELD))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    s.drag = Some((Drag::Pan, e.position));
                    w.focus(&s.focus);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    s.drag = Some((Drag::Pan, e.position));
                    w.focus(&s.focus);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, _| s.drag = None))
            .on_mouse_up(MouseButton::Middle, cx.listener(|s, _, _, _| s.drag = None))
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                let Some((kind, last)) = s.drag else { return };
                if e.pressed_button.is_none() {
                    s.drag = None;
                    return;
                }
                let dx = f32::from(e.position.x - last.x);
                let dy = f32::from(e.position.y - last.y);
                match kind {
                    Drag::Pan => {
                        s.pan.0 += dx;
                        s.pan.1 += dy;
                        s.auto_fit = false;
                    }
                    Drag::Card(id) => {
                        s.terms[id].x += dx / s.zoom;
                        s.terms[id].y += dy / s.zoom;
                    }
                }
                s.drag = Some((kind, e.position));
                cx.notify();
            }))
            .on_scroll_wheel(cx.listener(|s, e: &ScrollWheelEvent, _, cx| {
                let dy = f32::from(e.delta.pixel_delta(px(24.)).y);
                s.zoom_at(
                    f32::from(e.position.x) - SIDE,
                    f32::from(e.position.y) - HEAD,
                    (dy / 180.).exp(),
                );
                cx.notify();
            }));

        // Same chain configuration as the Tauri SVG: horizontal per row,
        // vertical through the first column.
        let segments: Vec<_> = (1..self.terms.len())
            .filter_map(|id| {
                let other = if id % GRID_COLS == 0 {
                    id - GRID_COLS
                } else {
                    id - 1
                };
                let center = |i: usize| {
                    let t = &self.terms[i];
                    (
                        (t.x + CARD_WIDTH / 2.) * zoom + pan_x,
                        (t.y + CARD_HEIGHT / 2.) * zoom + pan_y,
                    )
                };
                let (a, b) = (center(other), center(id));
                if a.0.max(b.0) < 0.
                    || a.1.max(b.1) < 0.
                    || a.0.min(b.0) > width
                    || a.1.min(b.1) > height
                {
                    None
                } else {
                    Some((a, b))
                }
            })
            .collect();
        graph = graph.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let mut path = PathBuilder::stroke(px((1.4 * zoom).max(1.)));
                    for ((a, b), (c, d)) in segments {
                        path.move_to(bounds.origin + point(px(a), px(b)));
                        path.line_to(bounds.origin + point(px(c), px(d)));
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(0x4c5268));
                    }
                },
            )
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full(),
        );
        let mut visible = 0;
        for (id, t) in self.terms.iter_mut().enumerate() {
            let (x, y) = (t.x * zoom + pan_x, t.y * zoom + pan_y);
            let (w, h) = (CARD_WIDTH * zoom, CARD_HEIGHT * zoom);
            if x + w < 0. || y + h < 0. || x > width || y > height {
                continue;
            }
            visible += 1;
            t.refresh_preview();
            graph = graph.child(
                div()
                    .id(("card", id))
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(7. * zoom))
                    .border_1()
                    .border_color(rgb(if self.selected == id { ACCENT } else { LINE }))
                    .overflow_hidden()
                    .bg(rgb(0x1a1e28))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                            s.use_terminal(id, e.click_count >= 2, w, cx);
                            s.drag = Some((Drag::Card(id), e.position));
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(28. * zoom))
                            .px(px(8. * zoom))
                            .bg(rgb(0x242938))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px((11. * zoom).max(5.)))
                            .child(format!("Agent {:03}", id + 1))
                            .child(
                                div()
                                    .text_color(rgb(status_color(t.status)))
                                    .child(t.status),
                            ),
                    )
                    .child(
                        div()
                            .px(px(8. * zoom))
                            .py(px(5. * zoom))
                            .text_size(px((10. * zoom).max(4.)))
                            .line_height(px((15. * zoom).max(6.)))
                            .font_family(MONO)
                            .text_color(rgb(GREEN))
                            .children(t.preview.iter().map(|line| {
                                div()
                                    .h(px((15. * zoom).max(6.)))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(line.clone())
                            })),
                    ),
            );
        }
        if let Some(trial) = self.trial.as_mut() {
            trial.visible_min = trial.visible_min.min(visible);
            trial.visible_max = trial.visible_max.max(visible);
        }
        if let Some(note) = &self.note {
            graph = graph.child(
                div()
                    .absolute()
                    .right(px(16.))
                    .top(px(16.))
                    .w(px(200.))
                    .px_3()
                    .py_2()
                    .text_size(px(13.))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(0x736944))
                    .bg(rgb(0x3b3421))
                    .child(if self.note_edit && note.is_empty() {
                        "Type note and press Enter".into()
                    } else {
                        note.clone()
                    }),
            );
        }
        graph = graph.child(
            div()
                .absolute()
                .right(px(10.))
                .bottom(px(7.))
                .text_size(px(10.))
                .text_color(rgb(MUTED))
                .child(format!(
                    "{:.0}% · drag canvas / scroll zoom / double-click terminal",
                    100. * zoom
                )),
        );
        let mut main = div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .child(graph);
        if self.drawer {
            let lines: Vec<SharedString> = if let Some(term) = self.terms.get_mut(self.selected) {
                term.emulator.screen_mut().set_scrollback(self.scrollback);
                let rows = term
                    .emulator
                    .screen()
                    .rows(0, TERM_COLS)
                    .map(SharedString::from)
                    .collect();
                term.emulator.screen_mut().set_scrollback(0);
                rows
            } else {
                Vec::new()
            };
            main = main.child(
                div()
                    .id("terminal-drawer")
                    .w_full()
                    .h(px(DRAWER))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(0x101318))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, w, _| w.focus(&s.focus)),
                    )
                    .on_scroll_wheel(cx.listener(|s, e: &ScrollWheelEvent, _, cx| {
                        let dy = f32::from(e.delta.pixel_delta(px(16.)).y);
                        s.scrollback = (s.scrollback as i32 + (dy / 8.).round() as i32)
                            .clamp(0, SCROLLBACK as i32)
                            as usize;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .h(px(30.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_3()
                            .text_size(px(12.))
                            .bg(rgb(CHROME))
                            .child(format!("Agent {:03} / terminal", self.selected + 1))
                            .child(Self::button(
                                "Close".into(),
                                "close",
                                |s, _| s.drawer = false,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .px_3()
                            .pt_1()
                            .font_family(MONO)
                            .text_color(rgb(GREEN))
                            .text_size(px(11.))
                            .line_height(px(12.2))
                            .children(
                                lines
                                    .into_iter()
                                    .map(|line| div().h(px(12.2)).whitespace_nowrap().child(line)),
                            ),
                    ),
            );
        }

        div()
            .id("lynx-team")
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(FIELD))
            .text_color(rgb(WHITE))
            .font_family("DejaVu Sans")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Team::keyboard))
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .child(sidebar)
                    .child(main),
            )
            .child(
                div()
                    .w_full()
                    .h(px(FOOT))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(CHROME))
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(format!(
                        "{} chunks received · {} bytes · cursor {}",
                        self.rows, self.bytes, self.seq
                    )),
            )
    }
}

fn status_color(status: &str) -> u32 {
    match status {
        "running" => GREEN,
        "done" => ACCENT,
        "blocked" => 0xf08181,
        _ => 0xf2bd72,
    }
}

fn main() {
    let addr: SocketAddr = std::env::var("LYNX_TEAM_FIXTURE_ADDR")
        .or_else(|_| {
            std::env::var("LYNX_POC_URL").map(|url| {
                url.trim_start_matches("http://")
                    .trim_end_matches('/')
                    .to_owned()
            })
        })
        .unwrap_or_else(|_| "127.0.0.1:8765".into())
        .parse()
        .expect("valid fixture IP:port");
    assert!(
        addr.ip().is_loopback(),
        "The simulator is intentionally local-only"
    );
    let config = request(addr, "GET", "/config", &[])
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok())
        .unwrap_or(Config {
            count: 100,
            rate: 0.,
        });
    let count = config.count.clamp(1, 1000);
    Application::new().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Lynx Team POC (GPUI)".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(move |cx| {
                    let (events, rx) = mpsc::sync_channel(4);
                    let (tx, commands) = mpsc::channel();
                    thread::spawn(move || listen(addr, events, commands));
                    let focus = cx.focus_handle();
                    window.focus(&focus);
                    let executor = cx.background_executor().clone();
                    cx.spawn(async move |weak, cx| {
                        loop {
                            executor.timer(Duration::from_millis(16)).await;
                            if weak.update(cx, Team::drain).is_err() {
                                break;
                            }
                        }
                    })
                    .detach();
                    Team {
                        terms: (0..count).map(Terminal::new).collect(),
                        focus,
                        rx,
                        tx,
                        connected: false,
                        rate: config.rate,
                        zoom: 1.,
                        pan: (0., 0.),
                        selected: 0,
                        drawer: false,
                        drag: None,
                        seq: 0,
                        rows: 0,
                        bytes: 0,
                        lost: 0,
                        trial: None,
                        auto_fit: true,
                        scrollback: 0,
                        note: None,
                        note_edit: false,
                        input_echo: None,
                    }
                })
            },
        )
        .expect("GPUI window");
    });
}
