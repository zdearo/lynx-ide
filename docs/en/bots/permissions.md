---
title: Permissions
description: Control what a bot can read, run and approve on its own - project access, commands, execution and MCP.
order: 3
icon: shield-check
---

# Permissions

Nothing is granted by default. The bot asks, you approve in the chat, and each permission is separate from the others: project access, commands, Team execution and MCP tools.

## Project access

A bot only reads and coordinates workers in the registered projects you released to it. The permission covers reading context and coordinating the project's Team; workers change code, never the bot directly.

- The bot asks with `bot_request` (`project`, `commands` or a configuration change). The chat card shows the title, items and reason, with **Approve** or **Refuse**. A pending request is not repeated and the bot never approves anything itself.
- Approving a `project` prepares the Team of the main worktree and records the access in the bot's configuration. A channel grants nothing.
- To see or withdraw access, open the bot's configuration (gear icon at the top): **Projects and teams it can access**, with **Remove** per project. Removing also removes that bot's Team workers.
- **Default project** is context only, not access (see [Projects](./projects.md)).

## Commands

In **Commands** (bot configuration, or the Tools tab → Execution & approvals), list patterns like `my-cli *`: the program first and `*` for the arguments.

- A command that does not match is refused, and so is one chained after an allowed one (`;`, `&&`, `$(...)`).
- Refused: empty patterns, patterns over 200 characters, with a line break or parenthesis, starting with `*`, and programs that run anything they are given (`sh`, `bash`, `zsh`, `fish`, `dash`, `ksh`, `csh`, `tcsh`, `sudo`, `su`, `doas`, `env`, `eval`, `exec`, `xargs`, `nohup`, `command`). Limit of 50 patterns.
- One pattern per line in **Add commands**. The bot can also ask, and you approve in the chat.

## Action approval

In **Actions** in the bot's configuration:

- **Ask before actions**: tool calls, commands and Team changes wait for your approval.
- **Act autonomously**: the bot acts without asking, within what was already granted. It does not widen project access.

## Team execution

In **Tools → Execution & approvals → Execution**:

| Mode                               | Effect                                                                                                     |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| **Existing permissions** (default) | Uses your Commands rules. Team workers are not isolated and can run outside the worktree                   |
| **Worktree only**                  | Local task commands stay inside the assigned worktree, offline, without your home directory or credentials |

Lynx shows whether isolation is available (**Check again** re-evaluates) and never switches modes on its own. Interactive Team workers under **Worktree only** need a **Host exception**:

- **One task**: applies to one pending task. Launch it in the assigned worktree; its terminal is not restored after a restart.
- **Always for a host**: applies to future tasks on that host until revoked.

An exception gives the workers from the bot's direct chats access to the files and credentials of the system account running them; confirm carefully. **Revoke** blocks future use but does not end running terminals (stop them separately). Revoking a host also removes its pending one-task exceptions.

## MCP tool approval

In **MCP approvals**, choose per server when to ask: **Bot default**, **Every tool** or **Selected tools** (up to 64 names, like `create_issue`). A call that needs an answer appears in the chat with the exact arguments; approving applies once to that call, and changing the arguments asks again. A configuration change needs its own card.

## Triggers

[Trigger](./triggers.md) turns have an even narrower scope and do not inherit commands, the browser or MCP; see that guide for what they can use.

## See also

- [Projects](./projects.md)
- [Connectors](./connectors.md)
