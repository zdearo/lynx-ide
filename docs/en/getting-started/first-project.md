---
title: First project
description: Add a repository, create a worktree and start an agent in a few minutes.
order: 2
icon: rocket
---

# First project

Prerequisite: Lynx [installed](./installation.md) and at least one agent turned on.

## 1. Add the project

On the start screen (**Add a project to get started**) or under **Home → Add project**, choose:

- **Open folder**: pick a git repository that already exists.
- **Clone repository**: enter the **Git URL** and, on this computer, the **Location**.
- **New project**: enter a **Project name**, choose the **Location** and confirm with **Create project**. Lynx creates the project folder inside that location and runs `git init` in it.

The same options work on another machine: pick it in **Machine** first.

If the folder you pick is not a git repository, Lynx tells you so. More in [Projects](../workspace/projects.md).

## 2. Create a worktree

Each task gets its own worktree, with a separate branch and folder.

1. In the project's `⋯` menu, use **New worktree** (or `Ctrl+Shift+N`; on macOS, `⌘N`).
2. Fill in **Name**, for example `feature/login`. It becomes the branch and folder name.
3. Under **Start from**, pick the base.
4. Click **Create worktree**.

More in [Worktrees](../workspace/worktrees.md).

## 3. Start an agent

An empty worktree says **Start an agent or open a shell.** Open the **New terminal** menu (`Ctrl+Shift+T`; on macOS, `⌘T`) and choose the agent or **Shell**. The terminal opens already inside the worktree folder.

The session in the sidebar shows the agent's status: `working`, `needs you`, `done` or `idle`. See [Terminals](../workspace/terminals.md).

## 4. Repeat in parallel

Create another worktree in the same project and start another agent. They work in isolation and never touch each other's files.
