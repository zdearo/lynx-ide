---
title: Projects and worktrees
description: Set a default project and route bot tasks to exact projects, worktrees and hosts.
order: 4
icon: folder-git-2
---

# Projects and worktrees

## Default project

In **Bot → Configuration → Default project**, choose a project or **No default project**.

The default is context only for requests that name no project. It **gives no access**, does not change the bot's folder and creates no worktrees. Access stays in [Permissions](./permissions.md#project-access). If the default project is no longer registered, the bot says so and asks you to pick another.

## Work across more than one project

In the same chat you can ask for work in different projects, as long as they were released to the bot.

1. `bot_list_workspaces` lists the registered projects, the default and the ones the bot can access.
2. `bot_list_workspaces` with `projectId` returns the exact worktrees and hosts (`worktree`, `hostId`) of the authorized project. A project without released access is refused.
3. The task names the destination in `lynx_member_add`, with `target` (`projectId` and, for a specific checkout, `worktree` and `hostId`).

Lynx checks the registry and the authorization before building the Team. It does not guess by name or path: if the destination does not resolve to exactly one registered checkout, nothing runs, and it does not switch checkout or machine.

## New work or continuation

- New, separate work: `lynx_worker_start` with worktree `new`.
- Same checkout: `current`.
- Continuing a task: the bot reuses the existing member (`lynx_assign` or `lynx_ask`). If the session closed and the task went back to pending, `previous` relaunches in the earlier checkout without opening another.

## Follow along

In **Activity**, each item shows the project, checkout and host. **Open in Team** opens the team that started the task.

## See also

- [Permissions](./permissions.md)
- [Triggers](./triggers.md)
