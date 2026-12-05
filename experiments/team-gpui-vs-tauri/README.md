# Lynx Team: GPUI vs Tauri

A standalone comparison of one Team session. Neither implementation changes the shipping Lynx application's source, release, or settings. Run the POCs separately against the same fixture, not at the same time.

## What it covers

- One Team canvas; agent cards, connections, statuses, terminal previews, agent navigation, pan, zoom, fit, reset, drag and a focused terminal.
- 100 concurrently alive local PTYs (or a configurable count). A deterministic standard-library Python child per PTY writes colored, synthetic code-agent output and echoes input. No model, API key, authentication, project repository or production PTY daemon is required.
- Both implementations consume the same loopback HTTP feed, polling at approximately 20 Hz. The fixture tracks bytes, received PTY chunks, live children and rejected/backlogged reads. Each client caps scrollback and uses its own terminal parser and UI.
- F9 starts the same 12-second sequence: pan and zoom, switch the focused terminal while probing echo, then pan and zoom again. For an automated X11 run, the driver starts a fresh fixture and app per run and alternates the first app per repetition.
- This is not an IDE or an implementation of the entire shipping Team flow. No real Codex, Git worktrees, persistence, agent orchestration, or production host integration. The fixture varies terminal output, not model computation.

## Build on Linux

Dependencies: modern stable Rust, Python 3, Node/npm, C build tools, GTK 3/WebKitGTK 4.1 development libraries and GPUI Linux dependencies (X11, xkbcommon, fontconfig, system GPU/Vulkan stack). On Debian the GTK packages include `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, and `libayatana-appindicator3-dev`. For an automated run use `xdotool`, an X11 display, and optionally ImageMagick's `import` for screenshots.

```sh
cd gpui
cargo build --release --locked
cd ../tauri
npm ci
npm run build
cargo build --release --locked --features custom-protocol --manifest-path src-tauri/Cargo.toml
cd ..
```

## Run

From the POC directory, run `python3 bench/fixture.py --count 100 --rate 20` and launch either binary from the paths produced by the builds. Both are desktop apps. Press F9 for metrics; the fixture records WebView metrics in `metrics.jsonl`, and GPUI also writes metrics to stdout. For automation on an isolated X11 display:

```sh
xvfb-run -a -s '-screen 0 1280x800x24' \
  python3 bench/run.py \
  --gpui "$PWD/gpui/target/release/lynx-team-gpui" \
  --tauri "$PWD/tauri/src-tauri/target/release/lynx-team-tauri-poc" \
  --count 100 --rates 0 5 20 --reps 3 --out runs
python3 bench/summarize.py runs/results.json
```

The rates are target chunks per second **per terminal**, with case 0 still keeping 100 processes and PTYs alive. Each emitted chunk has one or four lines. The recorded read chunk rate may differ because the OS can combine or split reads. The runner measures app process-tree CPU, peak proportional memory (PSS) and application callback intervals. Callback intervals are not directly a count of frames presented to a physical monitor. Input echo latency includes simulated PTY and polling; it is not a hardware input-to-photon measurement. Keep render backend, workload and display constant; report software rendering separately from physical GPU results.

[Measured results](RESULTS.md) · [Per-run data](RESULTS.csv)

## Inline node expansion

F8 creates groups of 1, 8, 24 and 48 terminal views inside their cards, five times each. F7 on Tauri uses the same test but mounts one xterm per frame. Both use the same 100 live simulated PTYs; neither re-creates them when opening a card. With X11 development headers installed, build the small timing probe and run the suite:

```sh
cc -O2 bench/x11-marker.c -lX11 -o lynx-x11-marker
xvfb-run -a -s '-screen 0 1280x800x24' \
  python3 bench/run-expand.py \
  --gpui "$PWD/gpui/target/release/lynx-team-gpui" \
  --tauri "$PWD/tauri/src-tauri/target/release/lynx-team-tauri-poc" \
  --marker "$PWD/lynx-x11-marker" --staged-tauri
```

The X11 probe detects the marker when all inline views are populated; it does not measure physical display scan-out. [Expansion results](EXPANSION.md) · [Per-event data](EXPANSION.csv).
