---
title: Team
description: Coordinate workers in a worktree from a conversation or a bot, with tasks, reports, questions and notes.
order: 2
icon: users
---

# Team

A worktree's Team is who works in it and who orchestrates whom. A coordinator (a [Chat](chat.md) conversation or a bot) splits work into tasks and starts a worker for each one. A worker lives for one task: once it has reported, its process ends. The workers of a Chat conversation or of a bot show inside it, in projects on an SSH host too, where the agent runs on the host; those of OMP or of an agent in a terminal are terminals, with a session in the sidebar. Those of a bot that lives on an SSH host run there and show inside its conversation.

## Startup context and roles

New Claude Code sessions managed by Lynx can receive a factual summary: project, worktree, current branch, host type, Team/node when applicable, and the Lynx skill when detected. The existing installed Lynx `SessionStart` hook attaches it without sending a chat message or replacing `CLAUDE.md` or `AGENTS.md`. This does not grant permissions, and attaching to a running terminal does not send it again. Codex, OpenCode and OMP are not enabled for native Lynx startup context here.

In **Settings → Agents & Team → Roles**, you can create or edit global roles and pick a project to manage its roles.

## Turn orchestration on

Under **Settings > Agents & Team > Team**:

- **Coordinate agents**: off by default. While off, every call to the orchestration tools is refused.

## Coordinate with an agent

Only an orchestrator can use the tools. A chat conversation joins the Team as orchestrator the first time it delegates; a bot orchestrates the members it creates. The agent calls the tools through the `lynx` skill (the Lynx CLI), and you only ask in plain language, for example "split this into tasks".

Typical flow:

1. The coordinator asks which agent, model and effort each worker should use, and whether the worker runs in the current worktree or a new one. A bot does not ask: it uses the project's last agent and model.
2. It creates members with a role, a task, an acceptance line and dependencies (a member starts only when everything it waits for is done).
3. It starts the workers and ends its turn. Reports arrive later, pasted into its session when it is idle.
4. When you ask, it merges the work of a worker that had its own worktree into the team's worktree (a conflict is undone and reported).

Main tools: `lynx_member_add`, `lynx_worker_start`, `lynx_ask`, `lynx_assign`, `lynx_check`, `lynx_worker_land`. A worker only reports (`lynx_report`), asks teammates (`lynx_member_ask`) and uses notes; it never orchestrates. There is no limit on workers, time or cost: you decide.

### Browser tabs in the Team

An orchestrator can share a worktree tab that its own session created with another real member of the same worktree's Team using `browser_tab_share` (`tabId`, `memberId`) and take it back with `browser_tab_revoke` (`tabId`, `memberId`). The person can also share and revoke from the tab's **Share tab** menu without the agent. The member the tab is shared with can list, select or use it by `tabId`, but cannot close it, duplicate it, close its browser, share it or revoke a share. Revoking, ending a session or closing the tab removes access at once; the tab still belongs to its original owner. Personal and bot tabs are outside this sharing. Details, arguments and limits in [Browser](../workspace/browser.md).

## Questions between members

A worker can ask a teammate; the teammate's answer reaches the orchestrator as a report.

## Notes

The work area's **Notes** tab holds the worktree's notes (decisions, reminders, context), with a visual or Markdown editor. You can link a note to an agent (**Agent context**): it discovers its linked notes with `lynx_note_read {}` and reads one by name on demand. Titles and contents aren't sent with startup or task assignments. Unlinking revokes new reads through the tool but does not erase text the agent already read.

## See also

- [Agents](overview.md)
- [Settings](../settings/overview.md)
