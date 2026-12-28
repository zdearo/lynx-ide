---
title: Chat
description: Talk to OpenCode about a worktree without a terminal, approving each action that asks for permission.
order: 3
icon: bot
---

# Chat

Chat is a second way to see a worktree: instead of the map of terminals, a conversation with the agent. It is still early.

## Turn it on

In **Settings → System → Layout**, choose **Chat** under **Worktree view**. Choosing **Canvas** brings the map back. Switching ends no terminal or conversation.

You need [OpenCode](https://opencode.ai) installed and signed in. It starts with your first message, in the selected worktree.

## Use it

- **Enter** sends and **Shift+Enter** breaks the line.
- When OpenCode asks for permission, the request shows in the conversation, with what an edit removes and adds.
- Each answer starts with a **Worked for** line, with the time and the number of steps. While the agent works, it shows the thought or tool of the moment. Click the arrow to see every step and thought.
- The stop button cancels the answer in progress.
- The new conversation button ends the agent and clears the screen.

Whether permissions are asked at all is decided by your OpenCode configuration.

## What Lynx changes

For the chat process only, Lynx turns off OpenCode's native subagents and adds an instruction to delegate through Lynx workers. Your configuration files are not edited.

## Current limits

- The conversation is not saved: closing Lynx erases it.
- Chat cannot start Lynx workers yet.
- There is no model choice on screen, no SSH hosts and no other agents.
