---
title: Projects
description: Add, organize into workspaces and groups, and remove projects from the list without deleting anything on disk.
order: 1
icon: folder-git-2
---

# Projects

A project is a git repository registered in Lynx. It appears in the **Projects** panel with its worktrees.

## Add

Under **Add project**, pick the machine in **Machine** (the field only shows when machines are registered; the default is **This computer**) and one of three options, the same on every machine:

- **Open folder**: a git repository that already exists.
- **Clone repository**: downloads a repository from a **Git URL**.
- **New project**: an empty repository, made with `git init` in a new folder inside the chosen **Location**.

Inside a workspace, **New group…** creates a group there.

## Organize

The sidebar has two levels of organization:

- **Workspace**: the top level, switched with the selector in the top strip: Ctrl+Shift+O (⌘O on macOS) opens it, Ctrl+1–9 (⌘1–9) switches, and each row's `⋯` renames or deletes it. Loose projects live in **No workspace**. The same `⋯` sets the workspace's icon under **Change icon…**.
- **Group**: one layer inside a workspace. Groups contain projects, not other groups.

Use **New workspace…** and **New group…** to create them. To move a project, use `⋯` → **Move project…** and pick the destination. Moving only changes the sidebar: files, worktrees and running terminals stay where they are.

Deleting a workspace or group does not delete anything on disk either: projects move up a level or go to **No workspace**.

Collapsed folders and workspaces show a summary on the right: projects, worktrees, running agents and agents that need you.

## Link to a folder on disk

On a workspace or group, choose **Choose folder…** (**Link to a folder on disk**). Lynx discovers the git repositories inside the directory, and new projects show up on their own. Use **Rescan folder** to reread it and **Unlink from disk…** to stop following; what was already created becomes ordinary items.

## Search and filter

**Search projects and branches** finds projects and branches. The **Active projects only** button beside the search shows only projects with a running terminal.

## Remove from the list

`⋯` → **Remove from list**. Nothing is deleted from disk and the worktrees stay where they are. Projects discovered by a linked folder only come back if you unlink that folder.

If the folder is gone, the project shows as **Not found**.

## Icon

In the project's `⋯` menu, **Change icon…** accepts PNG, JPG and WebP up to 5 MB and 4,096 px per side. **Use default** restores the original.

Next: [Worktrees](./worktrees.md).

## Separate windows

Use **Window → Open in new window** on a workspace, project, worktree or bot. A separate window shows only what you moved there, in a layout made for it:

- **Workspace:** a board of its sessions: needs you, working, done or idle. Open a card to work on it, and **Board** to come back.
- **Project:** its worktrees on the left, each with its sessions.
- **Worktree:** the sessions as tabs at the top.
- **Terminal:** the terminal alone.
- **Bot:** its threads, the conversation and the activity.

The buttons at the top show the main window, return what is on screen to it, and list what is waiting for you in this window.
