---
title: Projects and worktrees
description: Set a default project and route bot tasks to exact projects, worktrees and hosts.
order: 4
icon: folder-git-2
---

# Projects and worktrees

## Default project

In **Bot → Configuration → Default project**, choose a project or **No default project**. For a bot on an SSH host, the choices are the projects of that host you gave it access to.

The default is context only for requests that name no project. It does not change the bot's folder or create worktrees, and gives no access: a bot already sees every registered project. If the default project is no longer registered, the bot says so and asks you to pick another.

## Work across more than one project

In the same chat you can ask for work in different projects: the bot sees every registered one.

1. `bot_list_workspaces` lists the registered projects, the default and the ones the bot can access.
2. `bot_list_workspaces` with `projectId` returns the exact worktrees and hosts (`worktree`, `hostId`) of the authorized project. A project without released access is refused.
3. The task names the destination in `lynx_member_add`, with `target` (`projectId` and, for a specific checkout, `worktree` and `hostId`).

Lynx checks the registry and the authorization before building the Team. It does not guess by name or path: if the destination does not resolve to exactly one registered checkout, nothing runs, and it does not switch checkout or machine.

## New work or continuation

- New, separate work: `lynx_worker_start` with worktree `new`.
- Same checkout: `current`.
- Continuing a task: the bot reuses the existing member (`lynx_assign` or `lynx_ask`). If the session closed and the task went back to pending, `previous` relaunches in the earlier checkout without opening another.

## Follow along

In **Work**, each item shows the project, checkout and host. Open an item to read its report; **Open** goes to the worker's conversation. For a bot on a host, the item also shows the worker's card, and its conversation opens over the bot's; you read it and write in it.

## See also

- [Permissions](./permissions.md)
- [Triggers](./triggers.md)
