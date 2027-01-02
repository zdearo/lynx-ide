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

## A host bot in a project of this computer

A bot that lives on an SSH host sees the projects of this computer in `bot_list_workspaces` (`computer: "desktop"`) and asks for each with `bot_request`. The request shows in the chat and in the Inbox with a warning: **approving amounts to letting the bot's machine run commands on this computer, as you**. A grant covers one bot of one host in one project, is kept only on this computer and is removed in **Bot → Configuration → Projects**.

With it the bot delegates a task to a local worker (which shows in the conversation and in **Work** like a local bot's and does not stop to ask for permissions), reads, answers and stops that worker and receives its report, attaches a PNG of the project to the chat and leaves commands running in the project. Removing access closes its workers there and stops every command it left on this computer. With the computer off, the request waits on the host and is done later. The bot sees the name of every project with a checkout on this computer, so it knows which to ask for; no path is sent.

## Follow along

In **Work**, each item shows the project, checkout and host. Open an item to read its report; **Open** goes to the worker's conversation. For a bot on a host, the item also shows the worker's card, and its conversation opens over the bot's; you read it and write in it.

## See also

- [Permissions](./permissions.md)
- [Triggers](./triggers.md)
