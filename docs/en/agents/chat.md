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
- **Search sessions** is the history of every workspace: opened without typing, it lists sessions by date (Today, Yesterday, This week, Older), narrowed by the project filter and the **Archived** tab. Typing searches by title, project or branch, archived ones included.
- On the new session screen, below the box, are the chosen project's four latest sessions, to carry on with one.
- The sidebar shows only active sessions: those running or waiting for you, those you have not seen, the one on screen and those you opened since the app started. Reopening the app does not bring the opened ones back to the list. Open terminals are always listed. A project with nothing active shows only its name.
- Click the project's **+** to start a new session. Clicking its name folds it; the project of the session on screen stays open.
- The project's **⋯** has **Worktrees**, a submenu to create, remove and start sessions in each.
- Conversations are saved: after the app is closed they come back and the agent carries on. What it was doing when the app closed is interrupted.
- A conversation's **×** only takes it out of the sidebar: nothing is stopped, archived or deleted. It is not there while the conversation works or waits for you.
- **Archive**, in the row's **⋯** or right-click menu, stops the agent and puts the conversation away: it leaves the sidebar and the Inbox, and its workers are not deleted. Open or restore it from **Search sessions**; a message in it, such as a worker's report, also brings it back.
- To delete a conversation for good, use **Delete…** in its row's **⋯** or right-click menu, and confirm.
- A worker a bot started leaves the sidebar once it is done; it still opens from its card in the conversation that asked for it.

The list's filter icon groups sessions by **project**, **status** or **nothing**, sorts them **Manual** (drag, or Alt+↑/↓) or **Recent**, and shows **only active** ones.

## Work area

The work area sits to the right of the conversation and is driven from the top strip. First come the worktree's views, always available: **Files**, **Changes** (with the number of changed files), **Pull request** (with the state of its checks, once opened) and **Notes**. Then come the tabs of what you opened: terminals, files, **Browser** and **Emulator**. **+** opens a terminal, an agent, the browser or the emulator, and the button on the right shows or hides the area. `Ctrl+Shift+E` (macOS: `⌘⇧E`) opens Files and `Ctrl+Backquote` (macOS: `⌘+Backquote`) toggles the terminal. Hiding the area ends nothing.

The conversation starts at 600 px and never goes below 450 px; drag the divider (or use ← and →) to change it. A wider window grows the work area. In a narrow window the area covers the conversation.

## Use it

- Next to the agent is the **model** and **effort** (how hard it thinks) picker: the button always shows what is in use. The list is the one the CLI itself reports, searchable: in OpenCode pick the provider and then the model; in Claude, the model and then the version. The effort is below it. A new conversation starts with your last pick for that agent. You can change them between messages; the conversation carries on.
- Left of the send button is the answer's speed (**tok/s**), estimated from the text as it arrives, leaving out the pauses for tools and permissions.
- The message box grows with what you type, up to a limit; past it, it scrolls.
- **Enter** sends and **Shift+Enter** breaks the line.
- What the agent may do comes from **Launch mode** in Settings → Agents & Team → Agents: with YOLO it never asks, with Manual it asks before acting. A message that starts with `/plan` only plans: the agent reads and proposes, changing nothing. The next message without `/plan` goes back to the setting.
- Each file the agent changes shows in the conversation as soon as it changes, with the lines added and removed. Click a name to open the file and the arrow to see the diff. These are the agent's own edits, not those of workers or commands.
- When the agent asks a question (Claude Code and Codex), pick options or write your own answer and click **Answer**.
- What you send while it works waits above the box and goes when the answer ends.
- **@** finds a file of the worktree and puts its path in the message.
- **+** attaches images and files: an image goes to the agent, and any other file goes into the message as a path. You can also paste an image into the box. Up to 4 images per message (PNG, JPEG, WebP or GIF, up to 5 MB each).
- A reply shows the images the agent opens or a tool returns, and those it names by a path of the worktree. Click to enlarge. Images from the internet are not loaded.
- A conversation that finished or needs you is marked in the sidebar and the Inbox, and notifies you when the window is in the background.
- A session stays marked as working while one of its workers or, with Claude Code, a background command is still running. Background commands are listed above the message box, and the agent answers by itself when they end.
- When the agent asks for permission, the request shows in the conversation, with what an edit removes and adds.
- Each answer starts with a **Worked for** line, with the time and the number of steps. Thoughts and tools taken in a row share a one-line block, between the agent's replies, showing the step in course; click it to see them all.
- The stop button cancels the answer in progress.
- At the top right of the conversation, the ring shows the tokens in its **context**. Click it for the percentage used, the cache hit, what fills it (Claude Code only), how it grew and **Compact**, which asks the agent to summarise the conversation and free room (the same as sending `/compact`). It shows once the agent has said how much it uses.
- **New session** opens another conversation; the previous one stays in the list.

## Workers, browser and emulator

The chat's agent uses Lynx's tools as a terminal does. When it delegates, the conversation joins the worktree's Team as an orchestrator, and each worker's report reaches it as a message.

Claude Code, Codex and OpenCode workers show in a block inside the conversation, with their live steps, the time, permission requests and a stop button; when they finish they fold into a result line that expands. A worker's last message is its report. Each one ends when it is done, and the coordinator takes one up again only when the new task needs what it learned.

## What Lynx changes

In the chat's process only, Lynx turns off the agent's native subagents and adds an instruction to delegate through Lynx workers. Your configuration files are not changed.

## Current limits

- In a project on an SSH host the agent runs on the host, with the login there, and the turn goes on if the connection drops or the app closes. The agent delegates to Claude Code, Codex and OpenCode workers on the host itself, in the same folder or in a new worktree; the report reaches the conversation even with the app closed; the browser and the emulator do not work there yet, and attachments are images or text files up to 500 KB.
- OpenCode asks no multiple-choice questions in the chat.
