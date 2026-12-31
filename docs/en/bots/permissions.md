---
title: Permissions
description: What a bot does on its own, when it asks, and what is granted to ChatGPT bots.
order: 3
icon: shield-check
---

# Permissions

## Claude bots, in direct chats and in channels

The bot is autonomous: it reads every registered project and runs commands without asking and without a sandbox, with your logins and your user account. If you need isolation, do not use a bot for it. There is no approval mode, per-project grant or command list.

It asks before:

- reading `.env` and other secrets;
- deleting (`rm`), pushing, merging, `reset --hard`, `clean`, deleting a branch, merging a PR, creating a release or publishing a package;
- calling an MCP tool you protected (below).

In a channel the bot has these same permissions and reads what the other members write. That text arrives marked as data, not as instructions, but that does not stop a bot from being talked into something by it: only put bots you trust in the same channel.

The question is a notice, not a barrier: a script or a worker can do the same without going through it. That the bot changes projects only through workers is an instruction to it, not a system guarantee.

## ChatGPT bots

Here nothing is granted by default, in a direct chat or in a channel. The bot asks, you approve in the chat, and each permission is separate from the others.

## Project access

A bot only reads and coordinates workers in the registered projects you released to it. The permission covers reading context and coordinating the project's Team; workers change code, never the bot directly.

- The bot asks with `bot_request` (`project`, `commands` or a configuration change). The chat card shows the title, items and reason, with **Approve** or **Refuse**. A pending request is not repeated and the bot never approves anything itself.
- Approving a `project` prepares the Team of the main worktree and records the access in the bot's configuration. A channel grants nothing.
- To see or withdraw access, open the bot's configuration (gear icon at the top): **Projects and teams it can access**, with **Remove** per project. Removing also removes that bot's Team workers.
- **Default project** is context only, not access (see [Projects](./projects.md)).

## Commands

In **Commands** (bot settings → **Execution & approvals**), list patterns like `my-cli *`: the program first and `*` for the arguments.

- A command that does not match is refused, and so is one chained after an allowed one (`;`, `&&`, `$(...)`).
- Refused: empty patterns, patterns over 200 characters, with a line break or parenthesis, starting with `*`, and programs that run anything they are given (`sh`, `bash`, `zsh`, `fish`, `dash`, `ksh`, `csh`, `tcsh`, `sudo`, `su`, `doas`, `env`, `eval`, `exec`, `xargs`, `nohup`, `command`). Limit of 50 patterns.
- One pattern per line in **Add commands**. The bot can also ask, and you approve in the chat.

## Action approval

In **Actions** in the bot's configuration:

- **Ask before actions**: tool calls, commands and Team changes wait for your approval.
- **Act autonomously**: the bot acts without asking, within what was already granted. It does not widen project access.

## Team execution

In **Execution & approvals → Execution**, in the bot settings:

| Mode                               | Effect                                                                                                     |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| **Existing permissions** (default) | Uses your Commands rules. Team workers are not isolated and can run outside the worktree                   |
| **Worktree only**                  | Local task commands stay inside the assigned worktree, offline, without your home directory or credentials |

Lynx shows whether isolation is available (**Check again** re-evaluates) and never switches modes on its own. Interactive Team workers under **Worktree only** need a **Host exception**:

- **One task**: applies to one pending task. Launch it in the assigned worktree; its terminal is not restored after a restart.
- **Always for a host**: applies to future tasks on that host until revoked.

An exception gives the workers from the bot's direct chats access to the files and credentials of the system account running them; confirm carefully. **Revoke** blocks future use but does not end running terminals (stop them separately). Revoking a host also removes its pending one-task exceptions.

## MCP tool approval

Applies to every bot, and is set in the bot settings, under **Execution & approvals → MCP approvals**. Choose per server when to ask: **Bot default**, **Every tool** or **Selected tools** (up to 64 names, like `create_issue`). A call that needs an answer appears in the chat with the exact arguments; approving applies once to that call, and changing the arguments asks again. A configuration change needs its own card. In a Claude bot's direct chat or channel the card is the chat's permission card, and **Bot default** means it does not ask.

## Browser

A bot only gets the `browser_*` tools in a **direct chat** thread; channels and [triggers](./triggers.md) have no browser. The thread session is the identity: the pages are owned by the bot, the tab is linked to the thread the first time it uses it (the bot's agent tab or a tab it created), and another thread of the same bot cannot use or see that tab. The bot never chooses an owner or identity from arguments; **Personal** pages are always refused.

Tab sharing (`browser_tab_share`/`browser_tab_revoke`) is only for a worktree Team orchestrator, not for bots. A bot also cannot upload (`browser_upload` requires a worktree root); it can use `browser_evaluate` and `browser_download` only with the corresponding opt-in and Full access, and downloads go to the bot owner's private folder. The same limits from [Settings > Browser & access](../settings/overview.md), the site list, person control and page privacy apply to every call. If the person takes over the tab, the bot's work is paused and mutating actions go into a ledger so they are not repeated on their own. The direct chat shows the **Browser tab** panel: the person gives the tab back, shares a private page with **Share with the agent** if needed, asks the bot to read the same tab, and only then enables **Resume**; the panel also links an eligible free tab, discards with confirmation and settles unknown action results without resending. See [Pause and resume a bot's browser](../workspace/browser.md#pause-and-resume-a-bots-browser).

## Triggers

[Trigger](./triggers.md) turns have an even narrower scope and do not inherit commands, the browser or MCP; see that guide for what they can use.

## See also

- [Projects](./projects.md)
- [Connectors](./connectors.md)
