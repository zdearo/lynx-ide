//! Fidelity of `ScreenEmulator::replay` against the replay the app ships (`ScrollbackBuffer::replay`).
//! Each capture is fed to a fresh terminal three ways: the whole output (the reference), the current
//! replay, and the emulator's replay. The terminal is vt100, the one the emulator runs on, so this
//! checks the emulator's bytes against vt100's reading of the output. It is not an xterm.js check.
//!
//! The captures do not store their size. It is estimated from the content: the TUI draws to row 38
//! and its bars reach 89 columns, so 40 by 120 holds them. Both sides are fed at the same size, so a
//! different real size changes the wrapping of every side alike.

use std::num::NonZeroU16;

use super::screen_emulator::ScreenEmulator;
use super::scrollback_buffer::ScrollbackBuffer;
use vt100::capture::{BasicFormattedCaptureRange, BasicFormattedCaptureState};

const TUI_ALTERNATE_SCREEN: &[u8] = include_bytes!("replay_fixtures/tui_alternate_screen.bin");
const INK_MAIN_SCREEN: &[u8] = include_bytes!("replay_fixtures/ink_main_screen.bin");
const BACKGROUND_PERSISTS: &[u8] = include_bytes!("replay_fixtures/background_persists.bin");
const CLAUDE_MAIN_SCREEN: &[u8] = include_bytes!("replay_fixtures/claude_main_screen.bin");

/// Rows kept above the screen. The fixtures print up to about 3900 lines, so none is dropped here.
const HISTORY: usize = 5000;

fn rows() -> NonZeroU16 {
    NonZeroU16::new(40).expect("40 is not zero")
}

fn cols() -> NonZeroU16 {
    NonZeroU16::new(120).expect("120 is not zero")
}

/// The output in the pieces the reader hands the buffer: up to 16 KiB, cut between characters.
fn current_replay(capture: &[u8]) -> String {
    let text = std::str::from_utf8(capture).expect("a capture is UTF-8");
    let mut buffer = ScrollbackBuffer::new(1024 * 1024);
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + 16 * 1024).min(text.len());
        while !text.is_char_boundary(end) {
            end += 1;
        }
        buffer.push(text[start..end].to_owned());
        start = end;
    }
    buffer.replay()
}

fn emulator_replay(capture: &[u8]) -> String {
    let mut emulator = ScreenEmulator::new(rows(), cols(), HISTORY);
    emulator.feed(capture);
    emulator.replay()
}
/// Everything a view shows, compared field by field.
#[derive(Debug, PartialEq)]
struct Shown {
    alternate: bool,
    cursor: (u16, u16),
    hidden: bool,
    cursor_style: String,
    modes: String,
    history_len: usize,
    /// The history rows, then the visible rows, as text.
    text: Vec<String>,
    /// The visible rows, each cell with its colors and flags.
    cells: Vec<String>,
}

fn shown(bytes: &[u8]) -> Shown {
    let mut parser = vt100::Parser::new(rows(), cols(), HISTORY);
    parser.process(bytes);
    let screen = parser.screen();

    let mut full = String::new();
    let _ = screen.write_contents_formatted_basic(
        &mut full,
        BasicFormattedCaptureRange::Full(&mut BasicFormattedCaptureState::new()),
    );
    // Trailing blanks are not compared as text: the basic capture drops them, the emulator writes
    // them. Their colors are compared by `cells`.
    let text = without_sgr(&full)
        .split('\n')
        .map(|line| line.trim_end().to_owned())
        .collect();

    let (height, width) = (rows().get(), cols().get());
    let cells = (0..height)
        .map(|row| {
            (0..width)
                .map(|col| match screen.cell(row, col) {
                    Some(cell) => format!(
                        "{:?}/{:?}/{}{}{}{}{}{}{}",
                        cell.fgcolor(),
                        cell.bgcolor(),
                        u8::from(cell.bold()),
                        u8::from(cell.italic()),
                        u8::from(cell.underline()),
                        u8::from(cell.inverse()),
                        u8::from(cell.is_wide()),
                        u8::from(cell.is_wide_continuation()),
                        // A never-written cell and a space with the same style look the same on screen;
                        // the emulator writes the spaces out, the replay leaves the cells empty.
                        match cell.contents() {
                            "" => " ",
                            contents => contents,
                        },
                    ),
                    None => String::from("-"),
                })
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect();

    Shown {
        alternate: screen.alternate_screen(),
        cursor: screen.cursor_position(),
        hidden: screen.hide_cursor(),
        cursor_style: format!("{:?}", screen.cursor_style()),
        modes: format!(
            "keypad={} cursor-keys={} paste={} mouse={:?} encoding={:?}",
            screen.application_keypad(),
            screen.application_cursor(),
            screen.bracketed_paste(),
            screen.mouse_protocol_mode(),
            screen.mouse_protocol_encoding(),
        ),
        history_len: screen.scrollback_len(),
        text,
        cells,
    }
}

/// The basic capture writes SGR codes between the text; this removes them so only text is compared.
fn without_sgr(basic: &str) -> String {
    let mut out = String::new();
    let mut rest = basic;
    while let Some(start) = rest.find("\x1b[") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        rest = match after.find('m') {
            Some(end) => &after[end + 1..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// The fields that differ, with the first differing row of each list.
fn differences(expected: &Shown, actual: &Shown) -> Vec<String> {
    let mut out = Vec::new();
    if expected.alternate != actual.alternate {
        out.push(format!(
            "alternate screen: {} vs {}",
            expected.alternate, actual.alternate
        ));
    }
    if expected.cursor != actual.cursor {
        out.push(format!(
            "cursor: {:?} vs {:?}",
            expected.cursor, actual.cursor
        ));
    }
    if expected.hidden != actual.hidden {
        out.push(format!(
            "cursor hidden: {} vs {}",
            expected.hidden, actual.hidden
        ));
    }
    if expected.cursor_style != actual.cursor_style {
        out.push(format!(
            "cursor style: {} vs {}",
            expected.cursor_style, actual.cursor_style
        ));
    }
    if expected.modes != actual.modes {
        out.push(format!("modes: [{}] vs [{}]", expected.modes, actual.modes));
    }
    if expected.history_len != actual.history_len {
        out.push(format!(
            "history rows: {} vs {}",
            expected.history_len, actual.history_len
        ));
    }
    if let Some(line) = first_difference(&expected.text, &actual.text) {
        out.push(format!("text, {line}"));
    }
    if let Some(cell) = first_cell_difference(&expected.cells, &actual.cells) {
        out.push(format!("cells, {cell}"));
    }
    out
}

/// Where the first differing cell of the first differing row is, with both cells.
fn first_cell_difference(expected: &[String], actual: &[String]) -> Option<String> {
    let row = expected.iter().zip(actual).position(|(a, b)| a != b)?;
    let cells_of = |line: &str| line.split('|').map(str::to_owned).collect::<Vec<_>>();
    let (a, b) = (cells_of(&expected[row]), cells_of(&actual[row]));
    let col = a.iter().zip(&b).position(|(x, y)| x != y)?;
    Some(format!("row {row} col {col}: {:?} vs {:?}", a[col], b[col]))
}

fn first_difference(expected: &[String], actual: &[String]) -> Option<String> {
    if expected.len() != actual.len() {
        return Some(format!("{} rows vs {}", expected.len(), actual.len()));
    }
    expected
        .iter()
        .zip(actual)
        .position(|(a, b)| a != b)
        .map(|row| format!("row {row}: {:?} vs {:?}", expected[row], actual[row]))
}

/// The screen of the whole output, the current replay and the emulator's replay, compared.
fn check_capture(label: &str, capture: &[u8]) -> Shown {
    let reference = shown(capture);
    let current = shown(current_replay(capture).as_bytes());
    let emulator = shown(emulator_replay(capture).as_bytes());

    let current_diffs = differences(&reference, &current);
    assert!(
        current_diffs.is_empty(),
        "{label}: current replay differs from the output: {current_diffs:?}"
    );
    let emulator_diffs = differences(&reference, &emulator);
    assert!(
        emulator_diffs.is_empty(),
        "{label}: emulator replay differs from the output: {emulator_diffs:?}"
    );
    emulator
}

#[test]
fn a_full_screen_app_in_the_alternate_screen_is_repainted_the_same() {
    let shown = check_capture("tui", TUI_ALTERNATE_SCREEN);
    assert!(shown.alternate);
}

#[test]
fn an_ink_style_app_keeps_its_modes_and_hidden_cursor() {
    let shown = check_capture("ink", INK_MAIN_SCREEN);
    assert!(shown.hidden);
    assert!(shown.modes.contains("paste=true"));
}

#[test]
fn a_background_color_that_stays_set_is_repainted_the_same() {
    check_capture("background", BACKGROUND_PERSISTS);
}

#[test]
fn claude_classic_main_screen_is_repainted_the_same() {
    // Its frames move the cursor relatively: a replay that started anywhere else would draw them wrong.
    check_capture("claude", CLAUDE_MAIN_SCREEN);
}

#[test]
fn feeding_the_capture_in_pieces_gives_the_same_replay() {
    let whole = emulator_replay(INK_MAIN_SCREEN);
    let mut emulator = ScreenEmulator::new(rows(), cols(), HISTORY);
    for piece in INK_MAIN_SCREEN.chunks(16 * 1024) {
        emulator.feed(piece);
    }
    assert_eq!(emulator.replay(), whole);
}

#[test]
fn wide_characters_and_the_cursor_past_the_line_end_are_repainted_the_same() {
    // 2 wide characters per 4 columns, then a line filled to its last column: the cursor waits there.
    let capture = "漢字 ok 😀 end\r\n\x1b[1;4m漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字\x1b[0m";
    check_capture("wide", capture.as_bytes());
}

#[test]
fn private_modes_hidden_cursor_and_cursor_style_are_repainted_the_same() {
    let capture = "\x1b[?1h\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?25l\x1b[5 q\x1b[3;7Hcursor here";
    let shown = check_capture("modes", capture.as_bytes());
    assert!(shown.hidden);
    assert!(shown.modes.contains("cursor-keys=true"));
}

#[test]
fn an_sgr_state_that_stays_set_is_kept_into_the_next_text() {
    let capture = "\x1b[1;3;4;38;2;10;20;30;48;5;200mfirst\r\nsecond\r\n\x1b[0mplain";
    check_capture("sgr", capture.as_bytes());
}

#[test]
fn history_above_the_screen_is_repainted_the_same() {
    let capture: String = (0..300)
        .map(|line| format!("history line {line:05}\r\n"))
        .collect();
    let shown = check_capture("history", capture.as_bytes());
    assert_eq!(shown.history_len, 300 + 1 - 40);
}

/// Known gap: vt100 drops OSC 8, so the link is not replayed. The current replay keeps it.
#[test]
fn an_osc8_link_is_not_replayed_known_gap() {
    let capture = "see \x1b]8;;https://example.com\x07the link\x1b]8;;\x07 after";
    let current = current_replay(capture.as_bytes());
    let emulator = emulator_replay(capture.as_bytes());
    assert!(current.contains("\x1b]8;;https://example.com"));
    assert!(!emulator.contains("https://example.com"));
    // The text itself is the same; only the link is lost.
    assert!(differences(&shown(capture.as_bytes()), &shown(emulator.as_bytes())).is_empty());
}

/// Known gap: the main screen under the alternate one is not kept, so leaving the app shows it blank.
#[test]
fn the_main_screen_under_the_alternate_screen_is_lost_known_gap() {
    let before = "shell$ ls\r\nREADME.md\r\n";
    let app = "\x1b[?1049h\x1b[Hfull screen app";
    let leave = "\x1b[?1049l";
    let reference = shown(format!("{before}{app}{leave}").as_bytes());
    assert!(reference.text.iter().any(|line| line.contains("shell$ ls")));

    let mut emulator = ScreenEmulator::new(rows(), cols(), HISTORY);
    emulator.feed(format!("{before}{app}").as_bytes());
    let after_leave = shown(format!("{}{leave}", emulator.replay()).as_bytes());
    assert!(
        !after_leave
            .text
            .iter()
            .any(|line| line.contains("shell$ ls"))
    );
}

/// Known gap: vt100 does not track DECAWM (`?7`) nor `?1047`, so the emulator never replays them.
/// The current replay does: `?7l` is set when the output turned autowrap off, and `?1047h` on entry.
#[test]
fn autowrap_and_1047_are_not_replayed_known_gap() {
    let capture = "\x1b[?7l\x1b[?1047happ";
    let current = current_replay(capture.as_bytes());
    let emulator = emulator_replay(capture.as_bytes());
    assert!(current.contains("\x1b[?7l"));
    assert!(current.contains("\x1b[?1047h"));
    assert!(!emulator.contains("?7l"));
    assert!(!emulator.contains("?1047h"));
}
