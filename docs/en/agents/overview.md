---
title: Agents
description: Turn on Claude Code, Codex, OpenCode and OMP in Lynx, follow each session's status and choose how they start.
order: 1
icon: bot
---

# Agents

Lynx runs coding agents (CLIs) in terminals, each in its own worktree. This page shows how to turn an agent on, what that changes on your machine and how to read each session's status.

## Supported agents

Claude Code, Codex, OpenCode and OMP. Any other program still works as a shell or custom command, but gets no status, hooks or browser tools.

## Turn an agent on

1. Open **Settings** (`Cmd+,` on macOS, `Ctrl+,` elsewhere) and go to **Agents & Team > Setup**.
2. **On this computer** lists the agents found on your `PATH`. Switch on the one you want. Agents under **Not found on this computer** must be installed outside Lynx; then use **Check again**.
3. That's it: it takes effect immediately, with no confirmation. Sessions that are already open keep running as they were.

Turning an agent on does three things:

- Lynx follows its sessions (status in the sidebar).
- It shows up in the **New terminal** menu.
- It gets the [browser](../workspace/browser.md) tools and the `lynx` skill (also used by the [Team](team.md)).

To do that, Lynx writes **only its own entries** into the agent's settings (hooks, a plugin or extension, the skill and a permission for the Lynx CLI). Turning it off removes them. The rest of the agent's configuration is left alone.

Integration states: **Active** (ready), **Detected** (found, still off), **Partial setup** (an entry is missing: use **Repair Lynx integration**) and **Settings cannot be read** (fix the agent's config file, then **Check again**).

## Start a session

Use **New terminal** (`Ctrl+Shift+T` outside macOS, `Cmd+T` on macOS) and pick the agent. You can also run the agent's command in a plain shell: Lynx recognizes it from the foreground process or from its hooks.

### Launch mode

Under **Setup > New agent sessions > Launch mode**:

- **Manual** (default): each agent keeps its own permission prompts.
- **YOLO**: every agent you turned on starts with the flag that skips permissions (for example `--dangerously-skip-permissions` for Claude Code). Lynx asks you to confirm before enabling it. Only new terminals are affected.

### Launch arguments

Enable **Launch arguments** for an agent to type arguments after its command in every new terminal, for example `--model opus`. The text is a single line of up to 500 characters. With YOLO on, the YOLO flag comes before your arguments.

## Read the status

The sidebar shows, under each worktree, one badge per agent (up to 3, then `+X`). The status comes **only from the agent's own hooks**, never from terminal output:

| Status    | Meaning                                          |
| --------- | ------------------------------------------------ |
| Working   | The agent is working                             |
| Needs you | It waits for an answer or a permission           |
| Done      | Finished; stays marked until you look at the tab |
| Waiting   | No task in progress                              |
| Unknown   | No hook: Lynx only knows the process is running  |

Plain shells have no badge. A manual interruption sends no stop event, so the card can stay on **Working** until the next hook.

Collapsed folders and repos show a summary of running agents and of those that need you. If another workspace has an agent waiting, the workspace switcher flags it.

### Notifications

While the Lynx window is not in front, the system notifies you when an agent finishes (**Agent finished**) or needs you (**Agent needs you**). Adjust them in **Settings > System**. See [Settings](../settings/overview.md).

## Resume conversations

When the agent reports its conversation id, the ended session appears in the sidebar's resumable list. The resume button restarts the conversation with the same launch mode. Claude Code, Codex and OpenCode can resume; OMP reports no id and cannot.

## Fix with AI

If a hook rejects a commit or checks are failing, **Fix with AI** sends the agent a prompt with the error and the files involved. Only Claude Code, Codex and OpenCode are offered, and only when turned on.

## Plan limits

Under **Agents & Team > Plan limits**, Lynx shows in the footer how much of your Claude Code and Codex plans you have used, reading the numbers from the CLIs you already use. Choose used or remaining, compact or detailed layout, and the warning thresholds (**Getting close at**, **Almost used up at**). Turning off **Show in the footer** also stops the reading.

## Next steps

- Several agents cooperating: [Team](team.md).
- Agents on another machine: [SSH hosts](../remote/ssh.md).

Below the Inbox you can **pin up to three bots** (with the **pin** by **Bots**). Clicking one opens its chat in the centre without leaving Home; the arrow goes to the Bots screen.

## Inbox

The **Inbox**, at the top of **Home**, gathers what agents in every workspace are waiting on you for: chat permission requests (answered right there), agents waiting for a reply, finished work to review and what is still in progress. A terminal agent can only be answered in its terminal. **Esc** takes you back to where you were and the arrow keys walk the list.
