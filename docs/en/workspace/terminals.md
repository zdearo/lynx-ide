---
title: Terminals
description: Open shells and agents in a worktree, follow their status and learn how sessions are restored.
order: 3
icon: terminal
---

# Terminals

Each worktree has its own terminals, in tabs of the work area. A terminal always opens in the worktree folder.

## Open

Use the tabs' **+**, the terminal button in the top strip or `Ctrl+Shift+T` (macOS: `⌘T`), which opens a shell. In **+**:

- **Shell**: a plain shell.
- An agent (Claude Code, Codex, OpenCode, OMP): only listed if it is turned on in **Settings → Agents & Team → Agents**.

Close a tab with `Ctrl+Shift+W` (macOS: `⌘W`) or **Close terminal**. If the process is still alive, Lynx asks first (configurable).

## Agent status

The session in the sidebar shows the agent's status: `working`, `needs you`, `done`, `idle` or `status unknown`. The status comes from the agent's own hooks; without a hook it stays unknown. Plain shells have no status. Lynx can notify you when an agent needs you.

## Sessions and restoring

- When you reopen the app, a terminal that was open shows **Restore**. Restoring starts it again in the worktree, and an agent picks up its conversation.
- Closing Lynx with terminals running asks whether to **Keep them running** or **End them**.
- For SSH terminals, **Reconnect** returns to the same session on the host without restarting what was running.

## Settings

Under **Settings → Terminal**: shell, font, scrollback, **Copy selection on release**, **Close tab when the program exits** and **Confirm before closing a running tab**. A shell change applies to new terminals. Under **Settings → Agents & Team → Agents**, **Launch mode** switches between **YOLO**, the default (skips permission prompts), and **Manual** (keeps them). It applies to terminals and conversations.

Back: [Worktrees](./worktrees.md).
