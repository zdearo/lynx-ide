---
title: Installation
description: Download Lynx, check the requirements and get a coding agent ready to use.
order: 1
icon: download
---

# Installation

Lynx is a desktop app that runs several coding agents in parallel, each one in its own `git worktree`.

## Download

Choose Linux or Windows on the [downloads page](https://lynx.zdearo.dev/en/#download).

Installers are published with every release.

| System      | Formats                     |
| ----------- | --------------------------- |
| Linux x64   | `.AppImage`, `.deb`, `.rpm` |
| Windows x64 | `.exe` (NSIS), `.msi`       |
| macOS       | not available yet           |

## Requirements

Lynx uses the tools already on your machine:

- `git` 2.25 or newer.
- At least one agent on your `PATH`: `claude`, `codex`, `opencode` or `omp`.
- A logged-in `gh`, only if you want the pull request features (optional).

Because Lynx calls the installed `git`, your config, hooks and credentials still apply.

## Turn on your agents

1. Open **Settings → Agents & Team → Agents**.
2. Detected agents are listed under **On this computer**. Use **Check again** if you just installed one.
3. Switch on **Use NAME in Lynx**. This adds Lynx entries to the agent's own settings (so Lynx can follow its sessions) and gives it the browser tools. Switching it off removes them.

Only agents that are on appear in the **New terminal** menu.

## Updates

The app updates itself in **Settings → Updates**. On Linux only the AppImage updates itself; `.deb` and `.rpm` are left to your package manager.

## Built-in browser

The browser engine (about 140 MB) is not part of the installer. It is downloaded from inside the app, in **Settings → Browser & access**, the first time you need it.

## Next step

[Create your first project](./first-project.md).

## In-app help

Click the question mark in the sidebar to open the guide for the current section. You can search and switch languages offline. Agents and bots can read the same guides with `lynx_docs`.
