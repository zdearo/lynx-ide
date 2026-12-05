# Team POC · Tauri

An isolated native Tauri window for one synthetic Lynx Team. Start the shared fixture first (from the parent directory):

```bash
python3 bench/fixture.py --count 100 --rate 20
```

Then build and start the app in a separate terminal:

```bash
cd tauri
npm ci
npm run build
cargo build --locked --release --features custom-protocol --manifest-path src-tauri/Cargo.toml
./src-tauri/target/release/lynx-team-tauri-poc
```

Install the [Tauri system prerequisites](https://v2.tauri.app/start/prerequisites/) first. The app connects only to the fixture on `127.0.0.1:8765`; there is no login, database, agent API or use of a real repository.

- Click a card or the sidebar row to select an agent; the sidebar also centers it.
- The canvas supports dragging cards by the header, dragging the background to pan, pointer-centered wheel zoom, Fit, and Reset.
- Notes opens a temporary editable worktree note; it is not saved.
- The Terminal button, or double-clicking a card preview or sidebar row, opens the interactive xterm panel. Its keyboard input is sent to the selected fixture PTY and echoed back. Shift+Esc closes it without intercepting a shell's plain Escape.
- Every fixture stream is processed by a separate xterm headless emulator with bounded scrollback, whether or not its preview is visible. The focused panel is a full xterm browser frontend with bounded replay on switching. Canvas previews show three lines of parsed text (not ANSI colors); focused xterm preserves ANSI colors.
- F9 runs a 12-second pan/zoom→switch terminal→pan/zoom sequence and submits frame intervals and workload counters to the fixture's metrics file. Frame callbacks/RaF are not direct input-to-photon latency. Echo samples measure synthetic input through the fixture back to feed receipt, not display scan-out. This is a standalone POC, not a performance measurement of the existing Lynx release.

The side panel and all previews running concurrently are the matched benchmark target. It does not implement the production Team's workspace integrations, rich notes or note persistence, provider routing, inline full-sized terminal layout, collision avoidance/automatic reflow, or persistence. The fixture echoes keystrokes without running shell commands.
