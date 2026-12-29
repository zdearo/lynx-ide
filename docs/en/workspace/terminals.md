---
title: Terminals
description: Open shells and agents in a worktree, follow their status and learn how sessions are restored.
order: 3
icon: terminal
---

# Terminals

Each worktree has its own terminals, in tabs. A terminal always opens in the worktree folder.

## Open

Use the **New terminal** menu or `Ctrl+Shift+T` (macOS: `⌘T`), which opens a shell:

- **Shell**: a plain shell.
- An agent (Claude Code, Codex, OpenCode, OMP): only listed if it is turned on in **Settings → Agents & Team → Agents**.
- **Custom command…**: types the command into a new shell in the worktree, for example `claude --resume`, and runs it with **Run**.

Close a tab with `Ctrl+Shift+W` (macOS: `⌘W`) or **Close terminal**. If the process is still alive, Lynx asks first (configurable).

## Agent status

The sidebar shows one badge per agent: `working`, `needs you`, `done`, `idle` or `status unknown`. The status comes from the agent's own hooks; without a hook it stays unknown. Plain shells have no badge. Lynx can notify you when an agent needs you.

## Sessions and restoring

- When you reopen the app, a terminal that was open shows **Restore**. Restoring starts it again in the worktree, and an agent picks up its conversation.
- **Sleep terminal** puts the terminal to sleep (`sleeping`).
- Closing Lynx with terminals running asks whether to **Keep them running** or **End them**.
- For SSH terminals, **Reconnect** returns to the same session on the host without restarting what was running.

## Settings

Under **Settings → Terminal**: shell, font, scrollback, **Copy selection on release**, **Close tab when the program exits** and **Confirm before closing a running tab**. A shell change applies to new terminals. Under **Settings → Agents & Team → Agents**, **Launch mode** switches between **YOLO**, the default (skips permission prompts), and **Manual** (keeps them). It applies to terminals and conversations.

Back: [Worktrees](./worktrees.md).
