# Lynx Team POC: GPUI

Standalone native [GPUI](https://docs.rs/gpui/0.2.2/gpui/) application, not a WebView and not integrated into the production Lynx executable. Tested setup targets Linux/X11; no claim of Wayland/Windows parity. The pinned `vt100` parser keeps 80×18 cells and 120 lines of scrollback independently for each simulated agent. The selected session can be opened in the optional drawer or expanded inline. The inline renderer uses each existing parser directly rather than restarting the PTY or replaying raw text.

Start the shared fixture, then build and open the GUI in another shell:

```bash
python3 ../bench/fixture.py --count 100 --rate 20
cargo run --release --locked
```

A Vulkan-capable Linux environment (or software Vulkan for an explicitly software-only comparison), X11, fontconfig, freetype, and xkbcommon/X11 are required. The workbench defaults to the fixture at `127.0.0.1:8765`; set `LYNX_POC_URL` to choose another loopback endpoint. There are no credentials, connected providers, or software installs initiated by this application.

- Click a card to select, then double-click, press **Enter**, or click **Expand** to toggle its terminal inside the canvas. Expanded cards show all 18 live rows in place, reflow their row/column and update graph edges. Click an expanded terminal to give it the keyboard. The separate **Terminal** button still opens the optional drawer. Scroll the focused terminal for history and use Ctrl+Shift+V to paste plain text.
- Drag a card to move it; drag the background or middle button to pan. Wheel or +/− zoom. **Fit** fits current card positions and **Reset** restores the default grid.
- **+ Note** opens a single transient text note; Enter leaves editing. Notes, layout edits and sessions do not persist across POC restarts.
- **F8** runs five round-robin trials of expanding 1, 8, 24, and 48 inline cards (first N agent IDs). Each sample starts from a collapsed layout after 500 ms, and refits the full graph once the batch opens. Stdout records `POC_EXPAND_START`, `POC_EXPAND`, and `POC_EXPAND_DONE`. First frame and all-ready are scene paint callbacks, not presentation times. The 16×16 client marker at (2,2) changes from #182032 to #2ed177 when every target has visible 18-row content; it stays green at least 350 ms. Max gap includes the first callback on or after 250 ms past ready. A separate X11 scan can time the presented marker.
- **F9 Stress** runs the shared 12-second pan/zoom and terminal-switch sequence. The application emits `POC_METRICS {…}` to stdout with frame-start intervals, processed rows/bytes, sequence boundaries and the visible-node range. The four `POC_INPUT_ECHO` observations are send-to-feed loopbacks, not keyboard-to-photon measurements.

Rendering uses an independent canvas path for the 99 links and culls offscreen cards and lines. All 100 terminal emulators continue parsing their stream regardless of visibility. Previews, the inline surface and the drawer render monochrome terminal text; the escape codes themselves are parsed. This POC does not implement an IDE, real provider sign-in, a complete production terminal key map or accessibility/IME parity. The synthetic PTY producers are shared by both POCs and no real AI agents are invoked.
