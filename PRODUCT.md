# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

<!-- Inferred, not asked: a Tauri v2 desktop app whose UI is React in a webview (Linux first; macOS and Windows are targets). It follows desktop conventions, not a website's. -->

## Users

Developers who run several coding agents (Claude Code, Codex, OpenCode and other CLI agents) at the same time on the same codebase. They keep roughly 4 to 8 agents and worktrees active at once and switch between them all day. They work in a terminal-centric flow and care about speed. Inferred from the repository and the owner's environment: Linux with a tiling window manager, where the app often gets a half-screen, tall and narrow window (observed 950 x 1028 px).

The project is open source, so audiences beyond the author are in scope, though no other segment has been defined yet.

## Product Purpose

Lynx is an Agentic Development Environment: a desktop app that runs many coding agents in parallel, each isolated in its own git worktree, with terminals, agent status and code review in one place. Success means a developer can start, watch, steer and finish several agent tasks without juggling branches, stashes or terminal windows, and always knows which agent needs them.

## Positioning

Lynx is a terminal-first environment for running and reviewing parallel coding tasks. Each task gets a Git worktree, with agent terminals, status and code review kept together. A native Rust/Tauri backend owns processes and state, and React renders the interface. Fast interactions and low resource use are design goals; performance claims require measurements.

## Operating Context

- Each task is a git worktree with its own branch, created from a base ref. Worktrees live next to the repo in `<repo>-worktrees/`.
- Each worktree can hold several terminal sessions. An agent command is typed into a login shell, so the tab remains a shell after the agent exits.
- Agents run for minutes to hours in the background. The user glances across worktrees to see which agent is working, idle, or waiting for them.
- Repo state comes from Git, which stays the source of truth; the app only remembers which repos are open and what each worktree was branched from.

## Capabilities and Constraints

Built so far (backend): register repos, list/create/remove worktrees, PTY terminals with scrollback and typed events, SQLite persistence.

First interface scope: open a repo, list worktrees, create and remove a worktree, open terminals (shell or agent command) per worktree, see basic agent state (working or idle).

Later phases, not part of the minimal interface: diff review and commit/push, quick open and jump palette, GitHub/GitLab/Linear/Jira, embedded browser, orchestration, remote/SSH, mobile.

Constraints:

- Terminals die when the app closes in this phase; a separate PTY daemon is planned for a later phase.
- Must work on Linux, macOS and Windows; shortcuts use Cmd on macOS and Ctrl elsewhere.
- Frontend is React with shadcn/ui and Tailwind; the design uses the existing token system in `src/index.css`.
- The UI language, product name and visual identity are undecided.

## Brand Commitments

- **Visual direction: a compact, terminal-first workspace.** Keep the chrome dark and neutral, with three distinct zones: the project and worktree tree, terminal tabs and the source-control panel. Use compact type, rounded blocks set apart by the window frame (borders barely visible), status dots and agent glyphs so users can scan many worktrees without distracting from the terminal.
- **Craft bar: fast lists and keyboard-first actions.** Keep lists dense, consistent and responsive. Make frequent actions easy to find and use from the keyboard.
- **Get the core workflow right first.** Make it quick to find worktrees, switch terminals and see which agents need attention. Defer refinements to default panel visibility, sidebar density and status-bar emphasis until those basics work well.
- **Product name: Lynx**, as the initial name (owner's decision). User data lives in `~/.lynx/`; `LYNX_HOME` overrides it. The technical name of the project (repository, crate, package and bundle identifier) is `lynx-ide`.

## Evidence on Hand

Back performance claims with reproducible benchmarks. Do not invent comparisons, customer names or testimonials.

## Product Principles

- **Status over chrome.** The central question is "which agent needs me?", so agent state is the most legible thing on screen.
- **Terminal first.** Terminals are where the work happens; the interface frames them and never competes with them.
- **Instant and light.** Speed and low weight are the reason to exist. Nothing blocks the interface, and every interaction responds immediately.
- **Git is the truth.** The app reflects real repository state and never invents its own.
- **Keyboard-driven.** Frequent actions have shortcuts and a command surface; the mouse is optional.

## Accessibility & Inclusion

No product-specific standard established. Open decision: target at least WCAG AA contrast and full keyboard operation, since the product is meant for a wide audience.
