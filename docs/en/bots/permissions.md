---
title: Permissions
description: What a bot does on its own and when it asks.
order: 3
icon: shield-check
---

# Permissions

## In direct chats and in channels

The bot is autonomous: it reads every registered project and runs commands without asking and without a sandbox, with your logins and your user account. If you need isolation, do not use a bot for it. There is no approval mode, per-project grant or command list.

It asks before:

- reading `.env` and other secrets (ChatGPT / Codex bots do not ask here: Codex reads files through the shell);
- deleting (`rm`), pushing, merging, `reset --hard`, `clean`, deleting a branch, merging a PR, creating a release or publishing a package;
- calling an MCP tool you protected (below).

In a channel the bot has these same permissions and reads what the other members write. That text arrives marked as data, not as instructions, but that does not stop a bot from being talked into something by it: only put bots you trust in the same channel.

The question is a notice, not a barrier: a script or a worker can do the same without going through it. That the bot changes projects only through workers is an instruction to it, not a system guarantee.

## Differences between engines

- **ChatGPT / Codex:** uses your installed Codex and its sign-in (`codex login`). Lynx links the sign-in file into the bot's folder without reading it.
- **OpenCode:** refusing a question usually ends the reply there. Your OpenCode plugins still apply to the bot.
- On every engine, your global instructions, skills and MCP servers stay out of the bot.

## MCP tool approval

Applies to every bot, and is set in the bot settings, under **Execution & approvals → MCP approvals**. Choose per server when to ask: **Bot default**, **Every tool** or **Selected tools** (up to 64 names, like `create_issue`). A call that needs an answer appears in the chat with the exact arguments; approving applies once to that call, and changing the arguments asks again. A configuration change needs its own card. In a Claude bot's direct chat or channel the card is the chat's permission card, and **Bot default** means it does not ask.

## Browser

A bot only gets the `browser_*` tools in a **direct chat** thread; channels and [triggers](./triggers.md) have no browser. The thread session is the identity: the pages are owned by the bot, the tab is linked to the thread the first time it uses it (the bot's agent tab or a tab it created), and another thread of the same bot cannot use or see that tab. The bot never chooses an owner or identity from arguments; **Personal** pages are always refused.

Tab sharing (`browser_tab_share`/`browser_tab_revoke`) is only for a worktree Team orchestrator, not for bots. A bot also cannot upload (`browser_upload` requires a worktree root); it can use `browser_evaluate` and `browser_download` only with the corresponding opt-in and Full access, and downloads go to the bot owner's private folder. The same limits from [Settings > Browser & access](../settings/overview.md), the site list, person control and page privacy apply to every call. If the person takes over the tab, the bot's work is paused and mutating actions go into a ledger so they are not repeated on their own. The direct chat, a host bot's too, shows the **Browser tab** panel: the person gives the tab back, shares a private page with **Share with the agent** if needed, asks the bot to read the same tab, and only then enables **Resume**; the panel also links an eligible free tab, discards with confirmation and settles unknown action results without resending. See [Pause and resume a bot's browser](../workspace/browser.md#pause-and-resume-a-bots-browser).

## Triggers

[Trigger](./triggers.md) turns have an even narrower scope and do not inherit commands, the browser or MCP; see that guide for what they can use.

## See also

- [Projects](./projects.md)
- [Connectors](./connectors.md)
