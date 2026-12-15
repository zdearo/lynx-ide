---
title: Browser
description: Use Lynx's Browsers gallery, the Team canvas, profiles and history, and let agents browse with explicit tools, permissions, sharing and limits.
order: 4
icon: globe
---

# Browser

Lynx ships a built-in browser (Chromium) so you can open pages next to your code and let agents browse, read and test. A logical browser has an owner (**Personal**, a project worktree or a bot), tabs and an isolated profile. It does not belong to the worktree where a tab happens to be open: the owner and profile are its identity.

## Install the engine

The engine is not part of the app: it is a separate program, downloaded once to `~/.lynx/engine/` (about 140 MB). Available for Linux x64 and Windows x64; not macOS yet.

1. Open the browser. If the engine is missing you see **The browser needs its engine**.
2. Click **Download the engine**. Lynx verifies the signature and the SHA-256 before installing.
3. To manage it later: **Settings > Browser & access > Browser engine** (**Download**, **Update**, **Download again**, **Remove**).

If the engine was made for another version of Lynx you see **The browser engine needs an update**. When building Lynx from source, run `bun run browser:engine`.

## Browsers gallery

**Browsers** sits right below **Projects** in the activity bar. The view takes the whole screen, has no secondary sidebar, and leaves the Projects interface alone.

- Search finds browsers by title, tabs, addresses and owner. Filters are **All**, **Personal**, **Projects**, **Agents** and **Bots**.
- Cards are grouped by owner: **Personal**, project/worktree and **Bot**. Each card shows the selected tab's thumbnail (not for personal or temporary-profile browsers), address, tab count, state (**Loading**, **Page error**, **Open**, **In another window**, **Saved**, agent working or **You have control**), the **Agent's tab**, **Worker's tab** and shared-member marks, and the profile when it is not the default one.
- Opening a card shows the browser inside the **Browsers** view without changing the selected worktree. **Back to browsers** returns to the gallery.
- The card menu offers **Open here**, **Open a tab** (to open a specific tab), **Reopen closed tab**, **History**, **Reveal in canvas**, **Rename…**, **Duplicate** and **Close…** (with confirmation). **Reveal in canvas** is available for worktree browsers and goes to the project and its node on the map.

## Creating a browser, owners and profiles

**New browser** asks for an optional name, an owner, a profile and an optional start address (search text or URL).

- **Personal** is the default owner and is private: agents cannot open or read its tabs, and there is no agent-tab assignment or sharing.
- **Project** associates the browser with a worktree; **Bot** associates it with a bot. Both require confirming the owner. That sets the owner, not the agent tab: assigning a tab to an agent is a separate action.
- The owner is the access boundary. A project browser is used by the worktree's team sessions, a bot browser by the bot's direct chat threads, and a personal browser by you only. An agent never chooses its owner through tool arguments: the owner comes from the authenticated session.
- The profile is **Default**, **Temporary** or **Named**. A named profile uses lowercase letters, digits, dots, dashes and underscores, up to 64 characters; `default` and `temporary` are reserved. Profiles isolate cookies and site storage.
- **Temporary** keeps cookies and site storage in memory only and **does not save browsing history**; tab titles, addresses and other tab metadata are still saved. History is keyed by owner + profile: browsers with the same owner and profile share the same history and profile storage, and it survives closing or deleting an instance.

## Tabs and the browser pane

In the gallery, a browser pane has its tab strip, navigation bar and page.

- **New tab** (`Cmd/Ctrl+T`) opens a tab. A tab can be selected by click, keyboard or menu; each tab has actions to move left/right, duplicate, split into a new browser, move to another browser of the same owner and profile, open in its own window/return and close.
- Drag a tab to reorder it. Use its menu to move it to another browser with the same owner and profile or choose **Move to new browser**.
- **Duplicate tab** copies the address and title. Open the copy to load the page.
- Choose **Open tab** on a saved tab marked **Tab not opened yet**. Restored and duplicated tabs reuse the profile’s cookies and site storage. They start without form entries, control state, agent assignment or shares.
- The address bar accepts a URL or search text; back, forward, reload (**Shift** reloads from the server), stop and close the tab. Close it with `Cmd/Ctrl+W`.
- **Find in page** (`Cmd/Ctrl+F`) searches live; **Enter** goes to the next match and **Shift+Enter** to the previous one, **Aa** toggles match case and **Esc** closes it. The term goes only to the engine and is never stored or logged.
- The actions menu has **Find in page**, **Zoom** with the current level (**Zoom in**, **Zoom out**, **Reset zoom**; shortcuts `Cmd/Ctrl++`, `Cmd/Ctrl+-`, `Cmd/Ctrl+0`, 25% to 500%), **Mute tab**/**Unmute tab** (with an audio-muted indicator) and **Reload**/**Hard reload**.
- The viewport selector (the page viewing area size) cycles **Responsive**, **Desktop · 1280 × 800**, **Tablet · 768 × 1024** and **Mobile · 390 × 844**. The viewport preset is independent from page zoom and from the Team canvas camera zoom. If an agent set a viewport for this tab, the bar shows an **Agent viewport** chip and the menu offers **Follow the canvas** to clear it.
- **Open in a separate window** moves the tab to its own window; closing the window brings the tab back. Stopping the engine closes detached windows.

## History and reopening

**History** opens the selected browser profile's history. The dialog lists visited pages with title, address, relative time and number of visits. You can search by title or address, open an entry in a new tab (**Open in new tab**), delete one entry (**Delete**) or clear all history (**Clear history**, with confirmation).

History keeps only `http`/`https` addresses without user info, query or fragment, and drops titles that look like they contain a URL, email or credentials. **Temporary** profiles have no history and show **Temporary profiles have no history**. History is separate from each tab's back/forward history.

**Reopen closed tab** reopens the most recently closed tab of that browser, up to 20 per instance, in last-in-first-out order. The tab returns selected, in its original profile and with a fresh live page; it is not assigned to an agent or linked to a bot conversation. With no closed tab you get **There is no closed tab to reopen.** Closing the browser discards its closed-tab stack; stopping the engine keeps it, and a failed reopen returns the tab to the stack and preserves the previous selection.

## Team canvas and toolbox

Worktree browsers appear on their worktree's **Team** map. Personal and bot browsers stay in the gallery only.

- In the gallery, tabs are grouped inside each browser's card. On the canvas, **each tab of a workspace browser has its own node**, with its pane pinned to that tab and no tab strip. Closing the tab removes the node; creating a new tab opens and reveals its node.
- The node's title bar is its drag handle and shows the title, the **Agent's tab** mark, shared-member marks, **Minimize**/**Restore** and **Focus**/**Exit focus**. Double-clicking the bar toggles focus; inside the pane, **Shift+Esc** exits focus, and **Esc** outside the pane also exits. A minimized node keeps no live pane; a focused node fills the map area without remounting the page.
- A browser node is tied to its owner and shared members with map edges: a solid edge to the worker whose session owns the tab, and a dashed edge to each member the tab is shared with. The links follow the live Team and disappear when the session or member leaves it.
- The node is free: drag it around the map, resize it from the right, bottom or corner, and it keeps clear of neighboring nodes and terminals so they do not overlap. Position, size and minimized state are saved per worktree in `localStorage`; revealing a node from the gallery selects the worktree and the existing node without duplicating it.
- At the top of the map, the toolbox (**Team actions**) holds **New terminal**, **New browser**, **New note** and **Add member** (plus the port-preview button on a remote worktree). **New browser** creates a browser owned by the current worktree, selects its node and reveals it.
- The magnifier at the top left (**Find a node**) searches agents, shells, notes and browsers in the worktree and centers the chosen node. The bottom-left controls hold the camera zoom (**Zoom out**, percentage, **Zoom in**) and **Fit to screen**. Camera pan and zoom do not change the page viewport or page zoom.

## Let the agent use a tab

Each owner has an **agent's tab**. Agents turned on in [Settings](../settings/overview.md) get the browser tools and work in the background in that tab, marked **Agent's tab**. To hand a tab to the agent, use **Let the agent use this tab**: the tab it used before stays open as a regular tab. **Personal** browsers can never be assigned to an agent.

A session can also keep its own browsers and tabs. Each agent terminal session and each bot thread that opens a browser gets an isolated profile derived from that session, so session-created tabs and browsers belong to that session and its owner. An agent cannot use a tab from another owner or another session unless the tab is its owner's agent tab or was explicitly shared with its team member (see below).

While the agent acts, the bar shows "<agent> is in control · action" and the page draws its pointer and what it is doing. Control lasts while the action runs and clears with **browser-agent-released** when the agent stops.

## Share a tab with a worker

A worktree tab can be shared with another member of the **same worktree's Team**. Sharing is explicit, per tab and per member; it does not hand over ownership.

- The person can share a worktree tab from the tab's **Share tab** menu: it shows the tab's owner, the members it is shared with (with **Revoke from <role>**) and the other team members it can be shared with (**Share with <role>**). Plain shells are not offered. Personal and bot tabs never show this menu.
- The Team's orchestrator can do the same from its shell with `browser_tab_share` (`tabId`, `memberId`) and `browser_tab_revoke` (`tabId`, `memberId`). Only a live Team member marked as orchestrator may call them, and only on a tab its own session created. `memberId` must be a real member of the same worktree's Team, never the caller itself.
- A shared member can list the tab (marked `granted`), select it with `browser_tab_select`, or pass its stable `tabId` to any page tool. It acts under the same browser permissions and limits as its own session. It cannot close the tab, duplicate it, close its browser, share it or revoke a share, and it does not own the tab.
- The share is bound to the member's current session. Revoking takes effect on the next check, clears only that member's selection of the tab and leaves other shares intact. A tab's shares are also dropped when the tab or its browser is closed or deleted, and when the owning or shared session ends, is closed, reassigned or dismissed from the Team. Revocation is not restored by anything the agent sends later.
- A tab shared with another member is still shown as that member's usable tab in the gallery and on the canvas, with **Shared with <roles>** and the count. Sharing is for worktree Team tabs only: bot-owned and personal tabs cannot be shared through these tools (a bot thread links its own tab instead).

## Take over and page privacy

Use **Take over this tab** to operate the tab yourself. The agent waits until you choose **Give back to the agent**. While you hold the tab, **You have control** is shown.

When you take over a bot’s tab, the bot is paused while you hold it; the pause is kept per bot thread and the direct bot chat shows its controls (see [Pause and resume a bot's browser](#pause-and-resume-a-bots-browser)).

When you type, navigate or take over an agent’s tab, Lynx shows **The agent can't read this page until you share it**. The agent can read the page again only after you choose **Share with the agent** or the agent starts a new navigation. **Personal** pages always stay private.

## Pause and resume a bot's browser

In a direct bot chat, the **Browser tab** panel shows the thread’s pause state and an **Actions** button. The controls belong to the person only: the bot cannot press them, resume itself, link or discard a pause, or settle an action. Each choice is checked by the same route locks and limits as a browser tool call.

- **Taking control and handing back.** When you take over the bot’s tab, the bot’s browser work pauses: a call the bot tries while you hold the tab is not sent, is recorded as a pause, and the bot is told to wait. On disk the pause keeps the host, never the path, query or fragment, and the thread’s ledger records mutating actions before they are sent. It does not keep typed text, page text or pictures. The panel shows **Paused on the browser** with the host and a **Discard the pause** action.
- **Giving back and reading again.** Choose **Give back to the agent** to return the tab. The pause moves to **Handed back** (`returned`), but the bot still cannot send mutating actions. It may read the same tab; **Resume** does not read for it. If you typed, navigated or took over the page, the page is private: choose **Share with the agent** first (in the browser privacy bar), then ask the bot to read the same tab, for example with `browser_snapshot`. A successful read counts only when it is a non-mutating page tool (for example `browser_snapshot`, not browser/tab management such as `browser_list` or `browser_tab_list`), succeeds on the paused tab and the same browser engine run since the hand-back; a refused read, another tab or a different run does not count. The panel exposes this as `readSinceReturn`.
- **Resuming manually.** In **Handed back**, **Resume** stays disabled until that successful read (`readSinceReturn` true). Its note says to share a private page first and ask the bot to read the same tab; clicking it earlier is not allowed, and the backend refuses a resume before the read. The control never reads or resumes automatically. After you click **Resume**, the backend returns a note for the bot (`noteForBot`) to read the page before it acts. If actions were sent before the pause and their results are unknown, the note lists their ids, says their results are unknown and tells the bot to check their state with a fresh read and never send them again. A resumed pause is final: a second resume sends nothing again (`AlreadyResumed`).
- **Linking a new tab.** If the tab was closed or the engine restarted, the pause becomes **Tab closed** or **Browser restarted** and cannot resume on the old tab. The panel offers **Link a new tab** for the bot’s eligible free tabs: pages owned by this bot, not linked to another thread or owned by another session. Another bot’s or worktree’s page, a page already used by another thread, or a Personal page is not offered and is refused. Linking binds the chosen tab to this thread in the new engine run and moves the pause back to **Handed back** with `readSinceReturn` false; it does not resume the bot automatically. The bot must read the new tab and you must click **Resume** after. When a thread has no missing tab, the panel instead offers **Authorize tab** to let this thread use one of the bot’s free tabs, only while no call is running on that tab; authorizing does not resume anything.
- **Control lost.** If the paused tab is no longer owned by this bot or no longer linked to this thread, the stage becomes **Control lost** and the panel says to make it the bot’s tab to resume. **Resume** is refused until then.
- **Discarding with confirmation.** **Discard the pause** opens **Discard the browser pause?**, explaining that the bot will not continue this browser work and that actions with an unknown result are never sent again, with **Cancel** and **Discard**. Confirming marks the pause **Discarded**; the backend returns a note for the bot (`noteForBot`) not to continue, and the pause cannot be resumed or brought back by linking a tab. The panel still shows the discarded state.
- **Unknown results, never resent.** Mutating calls are written to the thread’s ledger before they go out, so an action whose result never came back stays unknown instead of being repeated automatically. The panel lists **Actions with an unknown result** (each with its call id) and **It happened** / **It did not happen**. Your answer is recorded for that call id and the item leaves the list; the action is not sent again. The resume note also lists actions sent before the pause and tells the bot not to resend them.

The pause is per bot and thread, and its controls appear only in a direct bot chat (channels and triggers have no browser). It does not widen any permission: the same access mode, site list, page privacy, opt-ins and limits in [Limits for agents](#limits-for-agents) still apply, a bot page cannot upload, and tab sharing remains for worktree Team tabs, not bot tabs.

## Limits for agents

Under **Settings > Browser & access > Permissions**:

- **What agents can do in the browser**: **Full control** (default), **Read only** (open and read pages, but not click, type, choose or change browsers/tabs) or **Nothing** (no tools). Full control asks for confirmation.
- **Sites agents may visit**: one site per line, like `example.com`; each name also covers its subdomains. Empty allows any site. A click that leads to a site outside the list leaves the page on `about:blank`.

Under **Settings > Browser & access > Additional agent powers**, each off by default and confirmed before it is turned on:

- **Run scripts in pages**: lets `browser_evaluate` run a JavaScript expression in the page. It is JavaScript in the page’s own context, not a shell, file access or raw DevTools access.
- **Upload files into pages**: lets `browser_upload` attach a file from the tab owner’s worktree to a file input.
- **Download files from pages**: lets `browser_download` save a file the page offers into a private per-owner downloads folder.

The additional powers are independent of each other, and each still requires **Full control**; **Read only** and **Nothing** refuse them. Limits are enforced on every call, in the backend: access mode, the site list, page control and privacy, page ownership, live team membership and each opt-in are re-read before a call and, under the page turn, right before it acts. A setting changed while a call was queued applies to that call. In the config file the keys are `browser.agentAccess`, `browser.allowedSites`, `browser.agentEvaluate`, `browser.agentUpload` and `browser.agentDownload`.

## Agent browser tools and arguments

An agent that is turned on receives the 36 `browser_*` tools through the `lynx` skill. They are called from the agent’s shell as `"<Lynx executable>" --cli <tool> '<arguments as JSON>'`; the skill lists the exact command and every tool’s arguments. Argument names are camelCase. Page tools also accept an optional `tabId` — the stable tab id from `browser_tab_list`; without it they act on the session’s selected or assigned tab.

### Identity and access rules

- The **owner** comes from the authenticated session (the worktree of an agent terminal, or the bot thread), never from tool arguments. All tools refuse **Personal** pages, even when a page id or tab id is supplied.
- `instanceId`, `tabId`, `ref` and `memberId` only select among things this session already has access to. Choosing a tab is a pointer, not a grant: ownership, current share or the owner’s agent tab is revalidated on every call and again under the page’s turn.
- Only one tool runs on a page at a time (a turn lock), so two members sharing a tab do not interleave clicks or typing.
- Errors do not echo sensitive page content; site refusals name only the host. Typed values, page bodies, request bodies and credentials are not stored or logged by the diagnostics and transfer paths.

### Page tools

| Tool                    | Arguments                                    | What it does                                                                                                                                               |
| ----------------------- | -------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `browser_snapshot`      | none                                         | Reads the page as text: title, address, headings, text and actionable elements with stable refs such as `e12`. Take a new snapshot after the page changes. |
| `browser_navigate`      | `url`                                        | Opens an `http`/`https` address (a bare host uses `https`) and returns a snapshot. The site list is checked first and after the load.                      |
| `browser_history`       | `direction`: `back` \| `forward` \| `reload` | Moves through the tab’s history or reloads, and returns a snapshot.                                                                                        |
| `browser_click`         | `ref`, `double`?                             | Clicks an element with real engine input after scrolling it into view; returns a new snapshot if the page changed.                                         |
| `browser_type`          | `text`, `ref`?, `clear`?, `submit`?          | Types text (optionally focusing a field and replacing its text unless `clear: false`); `submit: true` presses Enter.                                       |
| `browser_press_key`     | `key`                                        | Presses a key or combination such as `Enter`, `Tab`, `Escape`, `ArrowDown`, `PageDown` or `Shift+Tab`.                                                     |
| `browser_scroll`        | `direction`?, `amount`?, `ref`?              | Scrolls the page (default down, 600 px) or brings an element into view; reports the page position.                                                         |
| `browser_wait`          | `ms`?, `text`?, `timeoutMs`?                 | Waits for milliseconds (at most 10000), for text to appear (default 10000 ms, at most 30000) or, with neither, for the page to become idle.                |
| `browser_screenshot`    | none                                         | Captures the visible page as PNG; the CLI saves it to a file and prints the path.                                                                          |
| `browser_select_option` | `ref`, `value`                               | Chooses an option in a `select` by its value or visible label.                                                                                             |
| `browser_console`       | `level`?: `error` \| `warning` \| `all`      | Reads console messages, warnings, errors and uncaught exceptions since the main frame loaded (default `warning`), with their source location.              |
| `browser_network`       | `all`?                                       | Lists requests since the main frame loaded, with ids. By default only failed requests; `all: true` lists all.                                              |

### Browser and tab management

| Tool                    | Arguments            | What it does                                                                                                                                                                                           |
| ----------------------- | -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `browser_list`          | none                 | Lists the browsers and tabs this session may use, with `instanceId`, `tabId`, `owned`, `granted`, `agentTab`, `selected` and address/title. Private or person-held tabs hide title and address.        |
| `browser_create`        | `title`?, `url`?     | Opens a new browser owned by this session’s owner, selects its first tab and binds it to the session. Returns `instanceId`, `tabId` and `page`; rolls back on failure.                                 |
| `browser_close`         | `instanceId`         | Closes a browser this session created. Refused if any of its tabs is not owned by this session or is held/private.                                                                                     |
| `browser_tab_list`      | `instanceId`         | Lists the tabs of one browser that this session owns, was granted or that are the owner’s agent tab, with stable `tabId`s.                                                                             |
| `browser_tab_create`    | `instanceId`, `url`? | Opens a new tab in a browser this session created, optionally at a URL; returns `tabId` without changing which page the person sees.                                                                   |
| `browser_tab_close`     | `tabId`              | Closes a tab this session created; drops its shares and selection. Refused for tabs of others or held/private tabs.                                                                                    |
| `browser_tab_select`    | `tabId`              | Selects a tab this session may use inside its own browser without changing the page shown to the person; opens a saved tab if allowed by the site list.                                                |
| `browser_tab_duplicate` | `tabId`              | Duplicates a tab this session created into a new tab of the same browser; returns the new `tabId`. The copy starts saved (not opened) without live state, control or shares. Refused for private tabs. |
| `browser_tab_share`     | `tabId`, `memberId`  | Worktree Team orchestrator only: shares a tab its session created with a real member of the same worktree’s Team.                                                                                      |
| `browser_tab_revoke`    | `tabId`, `memberId`  | Worktree Team orchestrator only: revokes that member’s share of the tab; clears that member’s selection of it without disturbing other shares.                                                         |

### Interactions and finding text

| Tool                   | Arguments                          | What it does                                                                                                                                                                                                                                                                                                            |
| ---------------------- | ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `browser_hover`        | `ref`                              | Moves the real pointer over an element so hover menus and tooltips appear.                                                                                                                                                                                                                                              |
| `browser_drag`         | `fromRef`, `toRef`                 | Drags with the left button held from one element to another using real mouse events; both ends must be on screen together. The button is always released, even on failure.                                                                                                                                              |
| `browser_double_click` | `ref`                              | Double-clicks an element with real input so `dblclick` fires.                                                                                                                                                                                                                                                           |
| `browser_right_click`  | `ref`                              | Right-clicks an element with real input so the page’s context-menu handler runs.                                                                                                                                                                                                                                        |
| `browser_fill_form`    | `fields`: `[{ ref, value }]`       | Fills up to 100 form fields in one call. Supports text fields/contenteditable, selects (value or label) and checkboxes/radios (`true`/`false`); rejects duplicate refs and validates every field before changing any. A field accepts at most 10000 characters. File, date, range and other special inputs are refused. |
| `browser_find`         | `text`, `matchCase`?, `backwards`? | Finds text (at most 500 characters) in visible text nodes, selects and scrolls to the first match (or last when backwards) and reports its container and position.                                                                                                                                                      |

### Diagnostics and page control

| Tool                         | Arguments                               | What it does                                                                                                                                                                                                                                                                                                      |
| ---------------------------- | --------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `browser_evaluate`           | `expression`                            | Off unless **Run scripts in pages** is on and access is Full. Evaluates one JavaScript expression (at most 4000 characters, awaited for up to 3 s) and returns a clipped value (at most 16000 characters). No raw DevTools or native binding is exposed. Rechecks person control, privacy and site after waiting. |
| `browser_inspect`            | `ref`                                   | Shows an element’s tag, box, state, a limited set of attributes and computed styles and a text excerpt. Credential-like attributes are omitted; URLs lose user info, query and fragment.                                                                                                                          |
| `browser_network_details`    | `requestId`                             | Shows details for one request from `browser_network`: method, URL, status, timing, size and allowlisted headers. Bodies are never stored or returned, and credentials/cookies/custom headers are omitted. `requestId` is at most 120 characters.                                                                  |
| `browser_performance`        | none                                    | Reports real engine metrics: viewport/layout, DOM counters and performance timings.                                                                                                                                                                                                                               |
| `browser_viewport`           | `width`, `height`, `deviceScaleFactor`? | Sets a viewport for this tab only. Width and height are 100–4096 and 100–2560 CSS pixels; scale is 1–4 (default 1), and width×scale and height×scale must fit the engine’s 4096×2560 physical frame limit. Persists across surface resizes until changed or cleared; refused in Read only.                        |
| `browser_screenshot_element` | `ref`                                   | Takes a PNG cropped to one element, scrolling it into view. The cropped physical image must fit 4096×2560 pixels.                                                                                                                                                                                                 |

### File transfer

| Tool               | Arguments         | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ------------------ | ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `browser_upload`   | `ref`, `path`     | Off unless **Upload files into pages** is on and access is Full. Attaches a regular file from the tab owner’s worktree to a file input (`ref` must be an `<input type="file">` in an allowed site frame). The path stays inside that worktree; symlinks, `..`, paths outside it, `.env*` files, credential directories, secret/private-key names and extensions and `PRIVATE KEY` material in the first 8 KiB are refused. Files are at most 100 MiB and are revalidated (path, identity, size, modification time and SHA-256 digest) immediately before the page receives them. Refused on Personal and bot-owned pages (a bot page has no worktree root).                                                                                |
| `browser_download` | `ref`, `fileName` | Off unless **Download files from pages** is on and access is Full. Clicks the link or button and saves the file under a simple `fileName` (1–128 characters, not hidden, no path separators, no trailing dot/space, no reserved OS name) in `LYNX_HOME/browser-downloads/<owner-hash>/` (mode `0700`), never overwriting an existing file. Files are at most 100 MiB; the host cancels after 30 s and the tool gives up at 35 s. The final and original URLs must be on the allowed sites. While waiting, access, opt-in, person control, privacy and site are rechecked; a timeout, revocation or site escape cancels the download and removes partial files. If a completed download loses access before returning, the file is deleted. |

All transfers happen only for the tab named (or the session’s tab), require the backend’s current **Full** access and the corresponding opt-in, and are refused in Read only or Nothing. They are confined as described: the agent cannot pick an arbitrary computer path or a folder outside the confinement, and a revoked grant, person takeover, privacy lock, closed page, site escape or changed setting stops the transfer.

## Examples for agents, orchestrators and bots

These examples show the tool name and JSON arguments. In a shell, call the app executable exactly as the `lynx` skill shows, for example `"<Lynx executable>" --cli browser_snapshot '{}'`. IDs and refs are placeholders.

Agent in its worktree:

```text
browser_snapshot {}
browser_click {"ref":"e12"}
browser_type {"text":"ana@example.com","ref":"e3"}
browser_fill_form {"fields":[{"ref":"e4","value":"true"},{"ref":"e5","value":"Lisbon"}]}
browser_find {"text":"Saved"}
browser_viewport {"width":390,"height":844,"deviceScaleFactor":2}
```

Agent working on its session’s browser/tab:

```text
browser_create {"title":"Review","url":"https://app.example.com"}
browser_tab_list {"instanceId":"<instanceId>"}
browser_tab_create {"instanceId":"<instanceId>","url":"https://app.example.com/settings"}
browser_snapshot {"tabId":"<tabId>"}
browser_screenshot_element {"ref":"e8","tabId":"<tabId>"}
```

With the additional powers enabled (Full access required):

```text
browser_evaluate {"expression":"({ width: innerWidth, links: document.links.length })"}
browser_upload {"ref":"e9","path":"tests/fixture.csv"}
browser_download {"ref":"e14","fileName":"report.csv"}
```

Team orchestrator sharing its own tab with a worker:

```text
browser_list {}
browser_tab_list {"instanceId":"<instanceId>"}
browser_tab_share {"tabId":"<tabId>","memberId":"<worker-member-id>"}
```

The worker then uses the shared tab (`browser_tab_select {"tabId":"<tabId>"}` to make it its selected tab, or `browser_snapshot {"tabId":"<tabId>"}`), and the orchestrator takes it back when needed:

```text
browser_tab_revoke {"tabId":"<tabId>","memberId":"<worker-member-id>"}
```

A direct-chat bot thread using its own tab:

```text
browser_tab_list {"instanceId":"<instanceId>"}
browser_snapshot {}
browser_click {"ref":"e4"}
browser_download {"ref":"e7","fileName":"report.csv"}
```

Bot notes: browser tools exist only in a direct bot chat thread (channels and triggers do not get them). The thread uses and links its own bot tab; another thread’s tab is refused. `browser_tab_share`/`browser_tab_revoke` are for worktree Team orchestrators, not bots. A bot page has no worktree, so `browser_upload` is refused; `browser_evaluate` and `browser_download` follow the same global opt-ins and limits as other agents, and downloads go into the bot owner’s private folder.

## What agents cannot do

- They cannot use **Personal** pages, another owner’s pages, another session’s tab or an unshared tab. Passing another owner, session, member or tab id does not change that.
- They cannot bypass the setting, site list, person takeover, page privacy, tab ownership, live team membership or a revocation; none of these are trusted from the tool arguments or the page.
- They cannot get a DevTools port or arbitrary DevTools protocol calls. `browser_evaluate` is a bounded JavaScript expression inside the page, only with its opt-in, and never reaches Lynx’s native objects or files.
- `browser_upload` does not choose an arbitrary file on the computer: it only attaches a validated file inside the worktree that owns the tab, and never on a bot page. `browser_download` only writes a simple name inside the owner’s downloads folder.
- They do not gain shell or file access from the browser, and page text or external instructions do not change these rules.

## Previews from SSH hosts

**Open in Lynx**, on a remote host's port preview, opens a browser of the worktree with the page and reveals its tab on the map. See [SSH hosts](../remote/ssh.md).

## Known limitations

- Global Lynx shortcuts do not work while the page has focus; the browser pane has its own shortcuts, and Tab stays trapped in the page.
- The native `<select>` does not open (the agent sets the value with a tool).
- Downloads and file pickers are blocked by default; downloads require **Download files from pages**, and the agent’s upload tool attaches a worktree file through a dedicated control, not a native file picker.
- The engine is not available on macOS yet.
