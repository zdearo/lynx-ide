# Lynx GPUI native preview

An opt-in native Rust/GPUI workbench alongside the existing Tauri app. The stable binary, profile, and release process are unchanged. Start with a disposable Git repo/worktree before editing a real checkout.

## Run

Validated build target: Linux x86_64, Rust stable (edition 2024), GPUI 0.2.2 with the **X11** backend. Run inside an X11 desktop or one with XWayland, with a working Vulkan driver. The Linux build also needs a linker, `pkg-config`, fontconfig, xkbcommon, xkbcommon-x11, and the system X11 client libraries (for example, development packages `libfontconfig1-dev`, `libxkbcommon-dev`, `libxkbcommon-x11-dev` on Debian). Windows, macOS and native Wayland have not been verified in this preview.

From this directory:

```sh
cargo run --locked --release -- --repo /absolute/path/to/local/git-repo
cargo run --locked --release -- --profile-db /absolute/path/to/app.db
cargo run --locked --release -- --inspect-profile --profile-db /absolute/path/to/app.db
```

Repeat `--repo` for multiple projects. Omit arguments to attempt to open the current Git folder. `--terminal` is an explicit opt-in to start a shell in the first loaded worktree. Otherwise no terminal, CLI or agent is started automatically. The graphical picker also accepts these paths where an XDG file chooser is available.

`--inspect-profile` is display-independent. It prints counts only and uses the same read-only importer as the workbench. The profile must be an explicitly selected, checkpointed `app.db`; the preview refuses pending WAL/journal data rather than asking users to delete it. Never copy a live SQLite file as a substitute for a checkpoint. For a completely disposable profile:

```sh
python3 tests/legacy-profile-fixture.py
```

Use the emitted `app.db` path in the commands above.

## What works in this slice

- **Workspaces:** browse Git-authoritative project/worktree roots, select real checkouts, and import legacy workspace/group names. Project/Team/Notes reading does not migrate or modify the source profile.
- **Team:** navigate a bounded native canvas with pan (middle mouse or trackpad/wheel), zoom (buttons or Ctrl+wheel), and Fit. Open and collapse a live worktree terminal without closing its process. The expanded view docks right, then below the map on compact windows. Saved Team cards are explicitly metadata, not running agents.
- **Terminals:** explicitly launch a real shell, or an installed `codex`/`claude` executable using its own CLI session. Basic PTY keyboard I/O, tab switching, bounded scrollback, and paste. Up to 100 sessions; only the selected visible terminal snapshots into GPUI. The current PTY renderer is text-only and does not yet match production xterm rendering, responsive terminal geometry, or full terminal input compatibility.
- **Files and Changes:** worktree-local search/list/filter with Git ignore rules; preview staged/unstaged diffs separately; edit bounded existing UTF-8 files directly. Save is explicit and checks the starting revision before replacing the file. Git reviews use raw worktree content while disabling configured executable filters, fsmonitor, external diff and textconv. Git write actions, PRs, syntax tooling and rich editing parity are not included. File writes affect the selected checkout, not the stable desktop profile.
- **Notes:** browse worktree-local Markdown source from the read-only import; no creation, writes or agent-context synchronization in this preview.

The live bot runtime, model settings/sign-in, worktree lifecycle, full Git/PR controls, browser, updater and release packaging still require real integration. See [the migration plan](MIGRATION.md).

## Verify

```sh
cargo test --locked --lib --bin lynx-gpui-next
cargo test --locked --no-default-features --lib
```

Tests use temporary Git checkouts, actual shells and PTYs, real Lynx SQL migrations and a disposable SQLite profile. The old fixture is isolated behind `--benchmark-fixture`; its native renderer timings are not timings of the default workbench. See the [benchmark report and visuals](evidence/README.md) for workload, raw results and visual-validation limits.
