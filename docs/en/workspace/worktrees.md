---
title: Worktrees
description: Create, pick a base, set the location and clean up worktrees, Lynx's unit of work.
order: 2
icon: git-branch
---

# Worktrees

The worktree is Lynx's unit of work. Terminals, tabs, diff and layout belong to a worktree, and each task gets its own, with its own branch and folder.

## Create

1. Project `⋯` → **New worktree**, or `Ctrl+Shift+N` (macOS: `⌘N`). The shortcut uses the project of the selected worktree.
2. **Name**: becomes the branch name (it must be a valid git branch name, such as `feature/login`) and the folder name. Characters other than letters, digits, `.`, `_` and `-` become `-` in the folder name.
3. **Start from**: pick the base branch. The list is searchable (**Search branches…**) and shows only part of the branches; type to narrow it.
4. **Create worktree**. The row reads **Creating …** until it is ready.

## Where they go

By default, next to the repository, never inside it: for `~/code/app`, worktrees go in `~/code/app-worktrees/NAME`.

To group them elsewhere, set **Settings → Projects → Worktrees → Worktrees folder** (an absolute path, or one starting with `~`). The destination becomes `FOLDER/REPOSITORY/NAME`. **Example destination** previews the result. The change applies to new worktrees only; existing ones are not moved.

## In the sidebar

The sidebar shows each project's sessions, with the branch when they run outside the original worktree. Worktrees are under the project's `⋯` → **Worktrees**, with their running terminals and actions.

## Remove

The project's `⋯` → **Worktrees** → the worktree → **Remove worktree…** deletes the folder and closes its terminals. The branch is deleted only if all its commits are merged; otherwise it is kept and Lynx tells you why.

With uncommitted changes, Lynx asks for extra confirmation: **Discard changes and remove** throws everything away and cannot be undone.

## Clean up after the merge

When the pull request is merged, the panel offers **Clean up worktree**: it removes the folder and the branch and closes the terminals. It stops if there are uncommitted changes.

Next: [Terminals](./terminals.md).
