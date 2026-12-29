---
title: Chat
description: Talk to Claude Code or OpenCode about a worktree without a terminal, approving each action that asks for permission.
order: 3
icon: bot
---

# Chat

Chat is a second way to see a worktree: instead of the map of terminals, a conversation with the agent. It is still early.

## Turn it on

In **Settings → System → Layout**, choose **Chat** under **Worktree view**. Choosing **Canvas** brings the map back. Switching ends no terminal or conversation.

Pick the agent next to the message box: [OpenCode](https://opencode.ai) or [Claude Code](https://code.claude.com). It has to be installed and signed in, and it starts with your first message, in the selected worktree. A conversation keeps its agent until you start a new one.

## Use it

- Next to the agent is the **model** and **effort** (how hard it thinks) picker: the button always shows what is in use. The list is the one the CLI itself reports, searchable: in OpenCode pick the provider and then the model; in Claude, the model and then the version. The effort is below it. A new conversation starts with your last pick for that agent. You can change them between messages; the conversation carries on.
- Left of the send button is the answer's speed (**tok/s**), estimated from the text as it arrives, leaving out the pauses for tools and permissions.
- The message box grows with what you type, up to a limit; past it, it scrolls.
- **Enter** sends and **Shift+Enter** breaks the line.
- When the agent asks for permission, the request shows in the conversation, with what an edit removes and adds.
- Each answer starts with a **Worked for** line, with the time and the number of steps. While the agent works, it shows the thought or tool of the moment. Click the arrow to see every step and thought.
- The stop button cancels the answer in progress.
- The new conversation button ends the agent and clears the screen.

Whether permissions are asked at all is decided by the agent's own configuration.

## What Lynx changes

For the chat process only, Lynx turns off the agent's native subagents (in Claude Code, its multiple-choice questions too) and adds an instruction to delegate through Lynx workers. Your configuration files are not edited.

## Current limits

- The conversation is not saved: closing Lynx erases it.
- Chat cannot start Lynx workers yet.
- There are no SSH hosts and no Codex.
