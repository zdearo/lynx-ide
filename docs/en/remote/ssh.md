---
title: SSH hosts
description: "Develop on another Linux machine over SSH: add the machine, copy accounts, open projects, use terminals that survive dropped connections and preview ports."
order: 1
icon: server
---

# SSH hosts

With an SSH host, the code, Git and agents run on the other machine and Lynx acts as the local interface. Terminals, files, changes, commits and pull requests of a remote project behave like those of a local one.

## Requirements

- A Linux x86-64 or ARM64 host.
- An alias in your `~/.ssh/config` that already connects **without a password** (SSH key). Lynx uses your OpenSSH non-interactively, with host key checking, and never asks for passwords.
- Git 2.25 or newer on the host (required). The GitHub CLI (`gh`) is optional.
- Git, `gh` and the agent CLIs use the **host's** login, not your computer's.

## Add a machine

Open **Settings → Machines**, use **Add machine** and click the machine. That is all: Lynx checks SSH and Git, saves the host, installs `lynx-server` and connects.

- The list shows the machines of your `~/.ssh/config`, with user, address and port, without those already added (entries with user `git`, used for code hosting, only show when searched). The same field filters, and **Enter** connects.
- For a new host, type its alias or `user@address`. For the latter, Lynx shows the block it will append to the config before you confirm.

Lynx only stops when there is something to solve, and goes on by itself afterwards:

- **First connection:** check the fingerprint and use **Trust this host**. If the key of a known host changed, Lynx will not connect.
- **No key:** **Copy my key** opens a terminal where the password is typed once and not saved. Without a key, Lynx creates `~/.ssh/id_ed25519` without a passphrase.
- **Git missing:** **Install** uses the host's package manager (APT, DNF, YUM, Pacman, Zypper or APK). With sudo, the password is typed in a temporary terminal and not saved. On Arch, Lynx never does a partial or full system upgrade.

Once **Connected**, you can open a project right there: pick a repository of the host (marked with the branch icon; other folders open on click) and use **Add project**, or in **Clone repository** enter the URL and use **Clone** (with a local project open, it comes filled in; local changes are never sent). **Skip project** or closing the window keeps just the machine.

`gh`, the agents (**Install** and **Sign in**) and copying your accounts live in the machine, on that same screen.

In **Copy accounts**, nothing is on by default. Claude Code uses a token from `claude setup-token` that you paste; Codex and OpenCode copy their login file; the GitHub CLI uses the local `gh` token. They go only over SSH, into `0600` files, never into logs, and are deleted when you remove the machine (the login the host already had is restored). Anyone with root on the host can use them. SSH private keys are never copied.

## The machine screen

**Settings → Machines** shows the machines as a **Map** (this computer linked to each one, with a solid line while connected; search, zoom with Ctrl/Cmd + wheel, drag to move) or a **List**, with their state and how many conversations run or wait for you. Click one and it opens right below with:

- **Running now:** conversations, workers, terminals (with memory and CPU) and open ports, with open and stop.
- **Health:** agents installed and signed in, Git, `gh`, disk and memory.

In the `⋯` menu: **Reconnect**, **Copy accounts**, **Update server** (says how many terminals and conversations will be interrupted before confirming), **Copy diagnostics** (version, host, state and error, no secrets), icon, **Edit server directory** and **Remove machine**.

## The Lynx server on the host

On first connection Lynx installs `lynx-server` on the host, verifying the SHA-256 and running `lynx-server --version`. It tries, in order, `~/.lynx-server/<version>/`, `$XDG_RUNTIME_DIR/lynx-server/<version>/` and the absolute path you set in **Server directory** (optional; useful when the home and runtime directories cannot run programs). Use **Reconnect** to test it.

The connection phase shows as **Connecting**, **Connected**, **Reconnecting**, **Offline** or **Unsupported**.

## Open projects from the host

In the Home panel, under **Add project**, pick the machine in **Machine**. The options are the same as on this computer: **Open folder** (browsing the machine's folders), **Clone repository** (the clone lives in a Lynx folder on the host, using the host's own access) and **New project** (`git init` in a new folder inside the chosen one).

The machine's name and state (connected, **Offline**, or **Reconnecting**, the last only after 2 seconds without a connection) show in one badge on the project, in the picker above the conversation, on sessions, in the Inbox and on bots. A worktree is created like a local one and is selected when ready; picking another machine in **Machine** prepares the repository there in the background, from an already published Git base: Lynx never pushes local changes.

## Terminal on the host

In **Settings → Machines**, open the machine and use **Connect** under **Terminal**. It is a plain login shell in the host's `$HOME`. Terminals of remote projects live in their own worktrees, like local ones.

A bot on this computer can also leave a command running in a worktree of a remote project it was given access to.

Remote terminals run in a process on the host (`pty-daemon`), so:

- The session **survives** an SSH drop and closing the app.
- On reconnect the terminal reattaches by itself; if the connection was lost, use **Reconnect** on the tab. Nothing that was running restarts.
- Closing the tab ends the session on the host.
- With two computers on the same session, the terminal takes the size of the one typing.
- When the app opens, Lynx only reconnects to hosts with open sessions and never launches anything unasked.

In the [Team](../agents/team.md), a remote worker with no connection shows as **SSH disconnected**.

## Preview ports

To see a development server from the host (for example Vite on port 5173) on your computer:

- When a process of the worktree opens a port, its chat shows **Open preview**.
- Under the machine's **Previews**, enter the **Remote port** (1 to 65535) and use **Forward port**. Start the server on the host first.
- Or, on a remote worktree, open the project's `⋯` → **Worktrees** → the worktree → **Preview…**: Lynx lists the ports opened by that worktree's processes, and **Open** shows the page in a [browser running on the host](../workspace/browser.md), with no tunnel.

A forwarded port reaches this computer only (loopback). Each preview offers **Open in Lynx** (shows the page in the window; the arrow goes back to the machine), **Open in browser**, **Close tunnel**, **Retry tunnel** and **Reconnect**. If SSH drops, the preview becomes **Disconnected**, reconnects on its own and the open address does not change. If you see "The preview page didn't load", check that the server is running on the remote port.

## Offline

If the machine drops, the chat warns after two seconds and offers **Reconnect** and **Copy diagnostics**; the agent keeps working on the host. What you send waits as **Pending**, can be edited or deleted, and is delivered once when the machine is back (even if the app was closed; large images may be lost when closing).

With two computers on the same conversation, the first answer to a permission or a question counts; a later one changes nothing.

## Remove a machine

**Remove machine** lists what is running and offers **Stop and remove** or **Remove, leave running**. Lynx forgets the machine and its projects and deletes the accounts it copied; files on the host are never deleted. If the host does not answer, **Remove anyway** forgets it regardless (the copies stay there).

## Common problems

- **Could not check this host**: try `ssh <alias>` in a plain terminal; it must log in without a password.
- **Unsupported**: the host is not Linux x86-64 or ARM64.
- **Could not run** on a tool: it exists but fails to run. Check it on the host.

## See also

- [Agents](../agents/overview.md)
- [Settings](../settings/overview.md)
