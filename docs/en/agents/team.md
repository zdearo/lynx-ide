---
title: Team
description: Use the Team map to coordinate several agents and bots in a worktree, with tasks, reports, questions and notes.
order: 2
icon: users
---

# Team

The Team is the per-worktree view that shows who works in it and who orchestrates whom. A coordinator agent splits work into tasks and starts a worker for each one; you follow everything on a map.

## Open the Team

Select a worktree and use the button with the branch name in the top bar (tooltip **Switch to team**). **Switch to terminals** takes you back. With no worktree selected you see "Select a worktree".

Agents started in the worktree's terminals join the Team on their own. To add someone by hand, use **Add member**:

- **Agents** lists installed CLIs on the worktree's host, with one card per agent.
- **Bots** lists your existing bots. Selecting one already on the map opens its node instead of duplicating it.
- A new agent gets a default name. A role is optional; with Claude, select **Configure a role before starting** if you want to set it before the first session.

A member without an orchestrator has no task: it only talks with the members it is paired with.

## Startup context and roles

New Claude Code sessions managed by Lynx can receive a factual summary: project, worktree, current branch, host type, Team/node when applicable, and the Lynx skill when detected. The existing installed Lynx `SessionStart` hook attaches it without sending a chat message or replacing `CLAUDE.md` or `AGENTS.md`. This does not grant permissions, and attaching to a running terminal does not send it again. Codex, OpenCode and OMP are not enabled for native Lynx startup context here.

In **Agent settings → Startup role**, a new role needs a display name, its instructions and a scope. **Global** is available across projects on this Lynx installation. **This project** is available in all worktrees of the project shown in Projects, including linked SSH worktrees. A name is unique within its scope; renaming doesn’t change which nodes use the role. These roles are stored by Lynx and don’t write files in the repository.

In **Settings → Agents & Team → Roles**, manage the same catalog without opening a terminal: create or edit a Global role, or select a project and edit its own roles. Settings does not assign a role to an agent.

Existing `.lynx/roles/<role-id>/ROLE.md` files appear under **This worktree**. They stay independent of the catalog and aren’t imported into it. Approve the displayed instructions before first use. If the instructions on an assigned role change, review them again before a new session. Saving doesn’t restart a running terminal or change provider settings.

## Read the map

Each card shows role, agent and model, status, and how long it has been running.

| Status           | Meaning                             |
| ---------------- | ----------------------------------- |
| Working          | Working                             |
| Needs you        | Waiting for you                     |
| Done             | Finished                            |
| Waiting          | Idle                                |
| Unknown          | No hooks                            |
| Closed           | Terminal closed                     |
| SSH disconnected | Remote worktree lost its connection |
| Failed           | Failed                              |

A member's panel shows **Task**, **Done when** (acceptance line), **Latest report** and what it waits for (`Waiting for <role>`). **Changed in this turn** lists the files changed during the turn and opens each in Changes; in a shared worktree the list is what was seen during the turn, not necessarily made by that worker.

Map tools: node search (agent, bot, shell or note), zoom, **Fit to screen**, **Focus terminal** and **Open terminal**. The preview button opens the ports of a remote worktree (see [SSH hosts](../remote/ssh.md)).

Each member's menu offers:

- **Open terminal** (or **Open chat** for a bot).
- **Orchestrator**: marks the member as an orchestrator. Disabled for bots (always orchestrators) and for members that already have members under them.
- **Dismiss**: removes the member. Stop its worker first if it is still running.

If an agent's terminal was closed, **Start again** starts a new agent in the same worktree. There is no conversation to reopen.

## Turn orchestration on

Under **Settings > Agents & Team > Team**:

- **Coordinate agents**: off by default. While off, every call to the orchestration tools is refused.
- **Close finished workers**: closes a worker's terminal once the coordinator has its report. The report stays; the terminal output does not.

## Coordinate with an agent

Only an agent in the worktree's Team marked as **Orchestrator** can use the tools. The agent calls them through the `lynx` skill (the Lynx CLI); you just ask in plain language, for example "split this into tasks".

Typical flow:

1. The coordinator asks which agent, model and effort each worker should use, and whether the worker runs in the current worktree or a new one.
2. It creates members with a role, a task, an acceptance line and dependencies (a member starts only when everything it waits for is done).
3. It starts the workers and ends its turn. Reports arrive later, pasted into its session when it is idle.
4. When you ask, it merges the work of a worker that had its own worktree into the team's worktree (a conflict is undone and reported).

Main tools: `lynx_member_add`, `lynx_worker_start`, `lynx_ask`, `lynx_assign`, `lynx_check`, `lynx_worker_land`. A worker only reports (`lynx_report`), asks teammates (`lynx_member_ask`) and uses notes; it never orchestrates. There is no limit on workers, time or cost: you decide.

### Browser tabs in the Team

An orchestrator can share a worktree tab that its own session created with another real member of the same worktree's Team using `browser_tab_share` (`tabId`, `memberId`) and take it back with `browser_tab_revoke` (`tabId`, `memberId`). The person can also share and revoke from the tab's **Share tab** menu without the agent. The member the tab is shared with can list, select or use it by `tabId`, but cannot close it, duplicate it, close its browser, share it or revoke a share. Revoking, ending a session or closing the tab removes access at once; the tab still belongs to its original owner. Personal and bot tabs are outside this sharing. Details, arguments and limits in [Browser](../workspace/browser.md).

Each worker's state in the **Workers** panel: Waiting, Running, Needs you, Turn ended (no report), Done, Failed and Stopped.

## Questions between members

The **Questions** list shows who asked whom and the state: Waiting for an answer, Needs you, Answered or Ended without an answer. A teammate's answer reaches the orchestrator as a report.

## Notes

The **Notes** tab holds the worktree's notes (decisions, reminders, context), with a visual or Markdown editor. You can pin a note to the map (**Show on Team map**) and link it to an agent (**Agent context**): that node can discover its linked notes with `lynx_note_read {}` and read one by name on demand. Titles and contents aren't sent with startup or task assignments. Unlinking revokes future reads through the tool but cannot erase text the agent already read.

## See also

- [Agents](overview.md)
- [Settings](../settings/overview.md)
