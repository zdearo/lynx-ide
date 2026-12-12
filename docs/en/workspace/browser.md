---
title: Browser
description: Use Lynx's built-in browser, install the engine, let agents browse within limits and take over whenever you want.
order: 4
icon: globe
---

# Browser

Lynx ships a built-in browser (Chromium) so you can open pages next to your code and let agents browse, read and test. Each tab belongs to a worktree.

## Install the engine

The engine is not part of the app: it is a separate program, downloaded once to `~/.lynx/engine/` (about 140 MB). Available for Linux x64 and Windows x64; not macOS yet.

1. Open the browser. If the engine is missing you see **The browser needs its engine**.
2. Click **Download the engine**. Lynx verifies the signature and the SHA-256 before installing.
3. To manage it later: **Settings > Browser & access > Browser engine** (**Download**, **Update**, **Download again**, **Remove**).

If the engine was made for another version of Lynx you see **The browser engine needs an update**. When building Lynx from source, run `bun run browser:engine`.

## Tabs

The **Browser** tab in the right panel lists the selected worktree's tabs: thumbnail, address, state (**Loading**, **Loaded**) and the mark of the agent working in it.

- **New tab** opens a tab; click a row to show it in the central area.
- The address bar has back, forward, reload and stop.
- **Open in a separate window** moves the tab to its own window; closing the window brings it back.
- The profile is ephemeral: no login is kept between runs.

## Let the agent use a tab

Each worktree has an **agent's tab**. Agents turned on in [Settings](../settings/overview.md) get the browser tools and work in the background in that tab, marked **Agent's tab**. To hand one of your tabs to the agent, use **Let the agent use this tab**: the tab it used before stays open as a regular tab.

While the agent acts, the bar shows "<agent> is in control" and the page draws its pointer and what it is doing.

### Take over

Use **Take over this tab** to operate it yourself. The agent waits until you choose **Give back to the agent**. A bot that was using the tab stays paused until you use **Resume the bot**.

## Limits for agents

Under **Settings > Browser & access > Permissions**:

- **What agents can do in the browser**: **Full control** (default), **Read only** (open and read pages, but not click, type or choose) or **Nothing** (no tools). Full control asks for confirmation.
- **Sites agents may visit**: one site per line, like `example.com`; each name also covers its subdomains. Empty allows any site. A click that leads to a site outside the list leaves the page on `about:blank`.

Limits are enforced on every call, in the backend.

## What the agent can do

Read the page (a snapshot with stable references), open addresses, go back and forward, click, type, press keys, scroll, wait, take screenshots, choose `select` options, and read the console and network requests (read-only). Clicks and keys go in as real engine input. The agent calls them through the `lynx` skill; see [Agents](../agents/overview.md).

So the agent never blocks, Lynx answers by itself what nobody is there to answer: `alert` is closed, `confirm` and `prompt` get "no", permissions (camera, microphone, location) are denied, and downloads and file pickers are blocked.

## Record steps as a skill

With the tab under your control, **Record steps** records what you do. When you **Stop**, review the steps, give it a name (lowercase letters, digits and hyphens) and a description, and choose the bot that keeps the skill (**Save as skill**). Nothing is saved until you confirm. Only the kind of each action is kept (for a click, the element's role and name, when safe); typed text, addresses and pictures never are.

## Previews from SSH hosts

**Open in Lynx**, on a remote host's port preview, opens the page in the worktree's Browser tab. See [SSH hosts](../remote/ssh.md).

## Known limitations

- Lynx shortcuts do not work while the page has focus; Tab stays trapped in the page.
- The native `<select>` does not open (the agent sets the value with a tool).
- The engine is not available on macOS yet.
