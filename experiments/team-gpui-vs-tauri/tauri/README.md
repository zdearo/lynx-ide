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
- The Terminal button opens the focused drawer. The arrow on a card or a double-click on its preview or sidebar row opens a full 80×18 xterm inside the canvas. Expanded nodes reflow their row and column and remain live if other nodes open. Click × to close an inline renderer. Keyboard input in a selected xterm is sent to its fixture PTY and echoed back; Shift+Esc closes the drawer without intercepting terminal Escape.
- Every fixture stream is processed by a separate xterm headless emulator with bounded scrollback, whether or not its preview is visible. The focused panel is a full xterm browser frontend with bounded replay on switching. Canvas previews show three lines of parsed text (not ANSI colors); focused xterm preserves ANSI colors.
- F8 opens 1, 8, 24, and 48 inline renderers in one event, five times each in round-robin order. F7 reserves the same geometry first, then mounts one cold xterm per animation frame as a control. It is not a full emulation of production Lynx, which also keeps live hosts mounted between reopens. Each new xterm hydrates from up to 8,192 characters of existing ANSI output and keeps processing the live feed. Readiness requires xterm to parse that replay and render nonempty DOM text; the next animation-frame callback turns the 16×16 top-left marker green. Each event logs its first and all-ready frame opportunity and largest callback gap through 250 ms after readiness. The marker remains green for at least 350 ms for external observation.
- F9 runs a 12-second pan/zoom→switch terminal→pan/zoom sequence and submits frame intervals and workload counters to the fixture's metrics file. Frame callbacks/RaF are not direct input-to-photon latency. Echo samples measure synthetic input through the fixture back to feed receipt, not display scan-out. This is a standalone POC, not a performance measurement of the existing Lynx release.

The matched benchmark targets are the interactive drawer under load and inline terminal expansion. This POC does not implement the production Team's workspace integrations, rich notes or note persistence, provider routing, or production collision avoidance/persistence. The fixture echoes keystrokes without running shell commands.
