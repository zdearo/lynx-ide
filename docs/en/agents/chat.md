---
title: Chat
description: Talk to Claude Code, Codex or OpenCode about a worktree without a terminal, approving each action that asks for permission.
order: 3
icon: bot
---

# Chat

Chat is a second way to see a worktree: instead of the map of terminals, a conversation with the agent. It is still early.

## Turn it on

In **Settings → System → Layout**, choose **Chat** under **Worktree view**. Choosing **Canvas** brings the map back. Switching ends no terminal or conversation.

Pick the agent next to the message box: [OpenCode](https://opencode.ai), [Claude Code](https://code.claude.com) or [Codex](https://developers.openai.com/codex). It has to be installed and signed in, and it starts with your first message, in the selected worktree. A conversation keeps its agent until you start a new one.

## Sessions

In the Chat layout the side bar shows each project with its **sessions**: conversations and terminals, with the branch beside those outside the original worktree. Several can work at once.

- **New session**, at the top of Home, opens one in the current worktree. Below the box you change the project and worktree, or create one, before sending.
- **Search sessions** looks through every session by title, project or branch.
- Click the project's **+** to start a new session. Clicking its name folds it; the project of the session on screen stays open.
- The project's **⋯** has **Worktrees**, a submenu to create, remove and start sessions in each.
- Conversations are saved: after the app is closed they come back and the agent carries on. What it was doing when the app closed is interrupted.
- A conversation's **×** deletes it, after you confirm.

The list's filter icon groups sessions by **project**, **status** or **nothing**, sorts them **Manual** (drag, or Alt+↑/↓) or **Recent**, and shows **only active** ones.

## Beside the conversation

In the top strip, **Browser** and **Emulator** open what belongs to the current worktree beside the conversation. A section's expand button, or an opened file, takes half of the window and the conversation keeps the other.

## Use it

- Next to the agent is the **model** and **effort** (how hard it thinks) picker: the button always shows what is in use. The list is the one the CLI itself reports, searchable: in OpenCode pick the provider and then the model; in Claude, the model and then the version. The effort is below it. A new conversation starts with your last pick for that agent. You can change them between messages; the conversation carries on.
- Left of the send button is the answer's speed (**tok/s**), estimated from the text as it arrives, leaving out the pauses for tools and permissions.
- The message box grows with what you type, up to a limit; past it, it scrolls.
- **Enter** sends and **Shift+Enter** breaks the line.
- When the agent asks for permission, the request shows in the conversation, with what an edit removes and adds.
- Each answer starts with a **Worked for** line, with the time and the number of steps. While the agent works, it shows the thought or tool of the moment. Click the arrow to see every step and thought.
- The stop button cancels the answer in progress.
- **New session** opens another conversation; the previous one stays in the list.

Whether permissions are asked at all is decided by the agent's own configuration.

## What Lynx changes

For the chat process only, Lynx turns off the agent's native subagents (in Claude Code, its multiple-choice questions too) and adds an instruction to delegate through Lynx workers. Your configuration files are not edited.

## Current limits

- Chat cannot start Lynx workers yet.
- There are no SSH hosts and no Codex.
