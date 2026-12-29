---
title: Chat
description: Talk to Claude Code, Codex or OpenCode about a worktree, without a terminal, with Lynx's workers, browser and emulator.
order: 3
icon: bot
---

# Chat

The conversation with the agent is a worktree's main screen. Beside it sits the work area, with terminals, files and everything else in tabs.

## Start

Pick the agent next to the message box: [OpenCode](https://opencode.ai), [Claude Code](https://code.claude.com) or [Codex](https://developers.openai.com/codex). It must be installed and logged in, and it starts with your first message, in the selected worktree. A conversation keeps its agent until you start a new one.

## Sessions

The sidebar shows each project with its **sessions**: conversations and terminals, with the branch beside those outside the original worktree. Several can work at once.

- **New session**, at the top of Home, opens one in the current worktree. Below the box you change the project and worktree, or create one, before sending.
- **Search sessions** looks through every session by title, project or branch.
- Click the project's **+** to start a new session. Clicking its name folds it; the project of the session on screen stays open.
- The project's **⋯** has **Worktrees**, a submenu to create, remove and start sessions in each.
- Conversations are saved: after the app is closed they come back and the agent carries on. What it was doing when the app closed is interrupted.
- A conversation's **×** deletes it, after you confirm.

The list's filter icon groups sessions by **project**, **status** or **nothing**, sorts them **Manual** (drag, or Alt+↑/↓) or **Recent**, and shows **only active** ones.

## Work area

The work area sits to the right of the conversation and is driven from the top strip. First come the worktree's views, always available: **Files**, **Changes** (with the number of changed files), **Pull request** (with the state of its checks, once opened) and **Notes**. Then come the tabs of what you opened: terminals, files, **Browser** and **Emulator**. **+** opens a terminal, an agent, the browser or the emulator, and the button on the right shows or hides the area. `Ctrl+Shift+E` (macOS: `⌘⇧E`) opens Files and `Ctrl+Backquote` (macOS: `⌘+Backquote`) toggles the terminal. Hiding the area ends nothing.

The conversation starts at 600 px and never goes below 450 px; drag the divider (or use ← and →) to change it. A wider window grows the work area. In a narrow window the area covers the conversation.

## Use it

- Next to the agent is the **model** and **effort** (how hard it thinks) picker: the button always shows what is in use. The list is the one the CLI itself reports, searchable: in OpenCode pick the provider and then the model; in Claude, the model and then the version. The effort is below it. A new conversation starts with your last pick for that agent. You can change them between messages; the conversation carries on.
- Left of the send button is the answer's speed (**tok/s**), estimated from the text as it arrives, leaving out the pauses for tools and permissions.
- The message box grows with what you type, up to a limit; past it, it scrolls.
- **Enter** sends and **Shift+Enter** breaks the line.
- The picker beside the model says what the agent may do: **Full access** (never asks), **Ask first** or **Plan** (reads and proposes, changes nothing). The default comes from **Launch mode** in Settings → Agents & Team → Agents: YOLO starts with Full access and Manual with Ask first.
- When the agent asks a question (Claude Code and Codex), pick options or write your own answer and click **Answer**.
- What you send while it works waits above the box and goes when the answer ends.
- **@** finds a file of the worktree and puts its path in the message.
- **+** attaches images and files: an image goes to the agent, and any other file goes into the message as a path. You can also paste an image into the box. Up to 4 images per message (PNG, JPEG, WebP or GIF, up to 5 MB each).
- A reply shows the images the agent opens or a tool returns, and those it names by a path of the worktree. Click to enlarge. Images from the internet are not loaded.
- A conversation that finished or needs you is marked in the sidebar and the Inbox, and notifies you when the window is in the background.
- When the agent asks for permission, the request shows in the conversation, with what an edit removes and adds.
- Each answer starts with a **Worked for** line, with the time and the number of steps. While the agent works, it shows the thought or tool of the moment. Click the arrow to see every step and thought.
- The stop button cancels the answer in progress.
- **New session** opens another conversation; the previous one stays in the list.

## Workers, browser and emulator

The chat's agent uses Lynx's tools as a terminal does. When it delegates, the conversation joins the worktree's Team as an orchestrator, and each worker's report reaches it as a message.

## What Lynx changes

In the chat's process only, Lynx turns off the agent's native subagents and adds an instruction to delegate through Lynx workers. Your configuration files are not changed.

## Current limits

- No SSH hosts.
- OpenCode asks no multiple-choice questions in the chat.
