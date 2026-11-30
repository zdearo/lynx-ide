//! Spike C2: a headless screen that repaints the state a view needs at the attach, instead of
//! replaying the bytes. It stands in for `ScrollbackBuffer::replay` and `replay_state.rs`, which
//! rebuild the same state from the output. Not used by the session yet.

use std::num::NonZeroU16;

/// A screen of `rows` by `cols`, with `history` rows kept above it.
pub struct ScreenEmulator {
    parser: vt100::Parser,
}

impl ScreenEmulator {
    pub fn new(rows: NonZeroU16, cols: NonZeroU16, history: usize) -> Self {
        Self {
            parser: vt100::Parser::new(rows, cols, history),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
    }

    /// The bytes that bring a fresh terminal of the same size to this state: the modes, then the
    /// history and the screen printed cell by cell (each cell with its own colors), then the cursor
    /// and the pen.
    // shortcut: vt100 keeps no OSC 8 link and no main screen under the alternate one, so neither
    // is replayed; the fidelity tests name each gap.
    pub fn replay(&mut self) -> String {
        let (cursor, hidden, alternate, modes) = {
            let screen = self.parser.screen();
            (
                screen.cursor_position(),
                screen.hide_cursor(),
                screen.alternate_screen(),
                screen.input_mode_formatted(),
            )
        };
        let mut out = String::new();
        if alternate {
            out.push_str("\x1b[?1049h");
        }
        out.push_str(&modes);

        // vt100's own basic capture leaves blank cells with the pen of the cell before them, so the
        // rows are written here, cell by cell.
        let history = self.parser.screen().scrollback_len();
        let (rows, _) = self.parser.screen().size();
        let lines = history + usize::from(rows.get());
        for line in 0..lines {
            let row = if line < history {
                // With the view scrolled up by `history - line`, its top row is history row `line`.
                self.parser.screen_mut().set_scrollback(history - line);
                0
            } else {
                self.parser.screen_mut().set_scrollback(0);
                u16::try_from(line - history).unwrap_or(u16::MAX)
            };
            let screen = self.parser.screen();
            out.push_str(&row_text(screen, row));
            if line + 1 < lines && !screen.row_wrapped(row) {
                out.push_str("\r\n");
            }
        }
        self.parser.screen_mut().set_scrollback(0);

        out.push_str("\x1b[0m");
        let (cursor_row, cursor_col) = cursor;
        if hidden {
            out.push_str("\x1b[?25l");
        }
        out.push_str(&format!("\x1b[{};{}H", cursor_row + 1, cursor_col + 1));
        out.push_str(&self.parser.screen().attributes_formatted());
        out
    }
}

/// One row, every cell written with its style. A wide character's second column is not written,
/// since the first one already takes both.
fn row_text(screen: &vt100::Screen, row: u16) -> String {
    let (_, cols) = screen.size();
    let mut text = String::new();
    let mut current = String::new();
    for col in 0..cols.get() {
        let Some(cell) = screen.cell(row, col) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let style = sgr_of(cell);
        if style != current {
            text.push_str(&style);
            current = style;
        }
        let contents = cell.contents();
        text.push_str(if contents.is_empty() { " " } else { contents });
    }
    text
}

/// The SGR that sets one cell's colors and flags from a reset.
fn sgr_of(cell: &vt100::Cell) -> String {
    let mut codes = vec![String::from("0")];
    for (on, code) in [
        (cell.bold(), "1"),
        (cell.italic(), "3"),
        (cell.underline(), "4"),
        (cell.inverse(), "7"),
    ] {
        if on {
            codes.push(code.to_owned());
        }
    }
    color_codes(cell.fgcolor(), 30, &mut codes);
    color_codes(cell.bgcolor(), 40, &mut codes);
    format!("\x1b[{}m", codes.join(";"))
}

/// `base` is 30 for the foreground and 40 for the background.
fn color_codes(color: vt100::Color, base: u8, codes: &mut Vec<String>) {
    match color {
        vt100::Color::Default => {}
        vt100::Color::Idx(index) if index < 8 => codes.push((base + index).to_string()),
        vt100::Color::Idx(index) if index < 16 => codes.push((base + 60 + index - 8).to_string()),
        vt100::Color::Idx(index) => codes.push(format!("{};5;{index}", base + 8)),
        vt100::Color::Rgb(red, green, blue) => {
            codes.push(format!("{};2;{red};{green};{blue}", base + 8));
        }
    }
}
