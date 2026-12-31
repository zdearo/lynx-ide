---
title: SSH hosts
description: "Develop on another Linux machine over SSH: add the host, prepare it, open projects, use terminals that survive dropped connections and preview ports."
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

## Add a host

1. Open the **Remote** view in the primary bar and use **Add host**.
2. **Step 1 of 2:** fill in **Display name** (for example `Gaming PC`) and **SSH alias** (for example `gaming-pc`), then **Continue**.
3. **Step 2 of 2, Prepare host:** Lynx checks SSH and the tools. Each requirement shows as Ready, Missing, Update needed or Could not run.
4. If something is missing, use **Install required tools**. Lynx installs only what is missing with the host's package manager (APT, DNF, YUM, Pacman, Zypper or APK). If sudo is needed, use **Install with sudo**: the password is typed into a temporary SSH terminal and Lynx **does not save it**. Wait for the host's prompt before typing; the password is not echoed.
5. Without automatic install, Lynx shows the command to run as an administrator (**Copy command**). Then use **Check again** until you see **Host ready**.

On Arch Linux, Lynx never performs a partial or full system upgrade: if Pacman cannot download packages, update Arch manually first.

## The Lynx server on the host

On first connection Lynx installs `lynx-server` on the host, verifying the SHA-256 and running `lynx-server --version`. It tries, in order, `~/.lynx-server/<version>/`, `$XDG_RUNTIME_DIR/lynx-server/<version>/` and the absolute path you set in **Server directory** (optional; useful when the home and runtime directories cannot run programs). Use **Check connection** to test it.

The connection phase shows as **Connecting**, **Connected**, **Reconnecting**, **Offline** or **Unsupported**.

## Open projects from the host

In the Home panel, under **Add project** → **From a remote host**:

- **Existing checkout**: registers a Git checkout that already exists on the other machine (enter the **Remote path**, such as `/home/me/projects/web`).
- **Clone**: downloads a repository from a **Git URL**, using the host's own access.

Pick the **SSH host** and confirm. The project shows with the `SSH · <host>` mark. Creating a worktree prepares the repository on the host in the background, from an already published Git base: Lynx never pushes local changes.

From there Files, Changes, commits, pull requests, **Fix with AI** and cleaning up a worktree after a merge work as they do locally, but run on the host. Two differences: **Open containing folder** is disabled in the remote explorer (the folder is not on this computer), and commit messages and PR text are drafted by the **host's** agent CLI.

## Terminal on the host

In the Remote view, pick the host, open the **Terminal** tab, then **Connect**. It is a plain login shell in the host's `$HOME`. Terminals of remote projects live in their own worktrees, like local ones.

Remote terminals run in a process on the host (`pty-daemon`), so:

- The session **survives** an SSH drop and closing the app.
- On reconnect the terminal reattaches by itself; if the connection was lost, use **Reconnect** on the tab. Nothing that was running restarts.
- Closing the tab ends the session on the host.
- When the app opens, Lynx only reconnects to hosts with open sessions and never launches anything unasked.

In the [Team](../agents/team.md), a remote worker with no connection shows as **SSH disconnected**.

## Preview ports

To see a development server from the host (for example Vite on port 5173) on your computer:

- On the host's **Previews** tab, enter the **Remote port** (1 to 65535) and use **Forward port**. Start the server on the host first.
- Or, on a remote worktree, open the project's `⋯` → **Worktrees** → the worktree → **Preview…**: Lynx lists the ports opened by that worktree's processes, and **Open** shows the page in a [browser running on the host](../workspace/browser.md), with no tunnel.

A forwarded port reaches this computer only (loopback). Each preview offers **Open in Lynx** (opens a worktree browser with the page; see the work area's **Browser** tab and [Browser](../workspace/browser.md)), **Open in browser**, **Close tunnel**, **Retry tunnel** and **Reconnect**. If SSH drops, the preview becomes **Disconnected**, reconnects on its own and the open address does not change. If you see "The preview page didn't load", check that the server is running on the remote port.

## Forget a host

**Forget host** disconnects the shell and tunnels and removes the entry; files and sessions on the host are not deleted. If the host still has projects in Projects, remove those shortcuts first, and close open terminals before removing a shortcut.

## Common problems

- **Could not check this host**: try `ssh <alias>` in a plain terminal; it must log in without a password.
- **Unsupported**: the host is not Linux x86-64 or ARM64.
- **Could not run** on a tool: it exists but fails to run. Check it on the host.

## See also

- [Agents](../agents/overview.md)
- [Settings](../settings/overview.md)
