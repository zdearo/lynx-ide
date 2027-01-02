---
title: Talk to a bot
description: An assistant with its own identity and memory that talks with you and delegates code to agents.
order: 0
icon: bot
---

# Talk to a bot

A bot is an assistant you keep over time: it has a name, instructions, memory, skills, MCP servers, connections and triggers, and it does not belong to a worktree. To change code, it delegates to agents (workers).

## Visual replies

When it makes the answer better, the bot replies with a card in the conversation, on any subject. It uses Lynx's own blocks or draws its own card in HTML, which Lynx shows isolated: with images and links, and it can be interactive, without reaching the app or the network beyond images. If a card freezes the app, it doesn't run by itself the next time.

## The Lynx bot

The first bot in the list comes with the app. It helps with anything you need and sets Lynx up for you: it creates bots with instructions, skills and an avatar, opens channels and tells you where things are.

It creates things right away. To change or delete an existing bot, or to change a setting, it shows a card and waits for your approval. It does not change permissions, accounts or keys.

You only pick its model (a Claude model). To turn it off, use **Turn off** in the row menu or Settings > Bots, where you can turn it back on. It has no triggers and does not move to an SSH host.

## Create

Bots and channels live in the **Bots** view of the side bar, with search, the last message and each one's state. The number on its button counts what waits for you in bots and channels. With no bot or channel picked, the centre lists what waits for you and what the bots are doing; click to open the conversation.

To keep a bot or channel at hand in **Home**, use the **⋯** or right click in the Bots view and choose **Pin to Home**. Pins (up to 6) show as squares above the projects, with their state (working or waiting for you), and open the chat without leaving Home. The **+** square pins another; right click a square to unpin it. With nothing pinned, Home shows none of this.

Use the **+** by **Bots**, then pick a name, an engine (Claude Code, ChatGPT / Codex or OpenCode, whichever is installed and signed in on this computer), a model and instructions.

## Appearance and states

Each bot has a shape, a mood, a colour and dark or light eyes. Pick them in the **Appearance** step when you create it, or later under **Appearance** in the bot's settings. The large preview follows the pointer, shows any state (idle, thinking, working, waiting, needs you, done, failed, asleep) and how the bot looks in the list and pinned. With nothing picked, Lynx derives the shape from the bot and keeps its colour.

- **Shapes:** the classic ones (circle, pebble, capsule...), Lynx's own (lynx, terminal, commit, bug...) and yours.
- **Moods:** neutral, happy, sleepy, surprised, suspicious, curious, proud, grumpy and yours. A mood holds under the states.
- **Colors:** the 12 colours and the ones you save. A colour with no contrast against the background gets a rim.

The avatar shows what is going on:

| Situation                | Avatar                                |
| ------------------------ | ------------------------------------- |
| Needs you                | Faces you, stretches, hops and shakes |
| Using a tool             | Bent over the work                    |
| Thinking                 | Head tilted, eyes up                  |
| Waiting for a worker     | Leaning, eyes narrowed                |
| Failed                   | Tipped, eyes half closed              |
| Answer you have not seen | Celebrates once, then happy eyes      |
| Ready                    | Still                                 |
| Quiet for 12 hours       | Eyes closed                           |

It blinks when it picks a message up and when it is done. Only an avatar that is visible and has something going on moves; with the system's reduced motion on, it holds still.

### Your own shapes, moods and colours

**Settings > Bot avatars** is the studio. **Create a custom shape**, in the bot's Appearance, opens that page.

- **Shape:** describe it ("a rocket") and an installed agent (Claude Code, Codex or OpenCode) draws it, on its own plan; or **Duplicate** any shape. In the editor, drag the eyes (or use the arrow keys), set their position, spacing and size, change the body's width and height and mirror it. A change that would break the limits is not applied.
- **Mood:** **New mood**, **Duplicate** or a description. Start from a preset and set each eye, the eyes' shape, the gaze, tilt, turn, height and squash.
- **Colour:** **New color**, from the picker or a `#rrggbb` code, saved with a name.

**Save** keeps it and **Discard** drops it. What you make belongs to this computer and any bot can wear it. A bot carries the definition of what it wears, so it holds on a host bot and after a move. Deleting one puts the bots of this computer that wore it back to the default.

An outside AI agent can edit the three libraries from any terminal, even with Lynx closed:

```sh
lynx-ide config list
lynx-ide config avatar-shapes save shape.json   # or - to read stdin; --replace writes over the same id
lynx-ide config avatar-moods list
lynx-ide config avatar-colors delete lime
```

`config list` describes each area's format and gives an example. Each entry is one file in `avatar-shapes/`, `avatar-moods/` or `avatar-colors/` of the Lynx folder (`~/.lynx`, or `LYNX_HOME`); an invalid file is ignored.

The avatar engine and the drawing prompt come from [Open Bot Avatar](https://github.com/DominikScholz/open-bot-avatar) (MIT).

## Talk

Clicking a bot opens its **main conversation**, where it left off. On the right, the work area has **Work**, **Files**, **Connections** and **Browser**; instructions, memory and access are in the bot settings (the gear at the top).

With Claude, the conversation uses the same screen as the [chat](../agents/chat.md): what the bot does shows as plain sentences, workers as cards and permission requests in the conversation itself. While it answers, what you send waits in a queue.

- The state shows in the Bots view list and on the pins: working, waiting for you, waiting for a worker, ready or failed. It also counts a thread you have not opened yet.
- Other conversations are optional and live inside the bot, under the **Conversations** button at the top. The most recent one you already had becomes the main one. A conversation that waits for you marks the bot and shows in the **Inbox**.
- The bot delegates without asking which agent or model to use (the last one used in the project, or whatever you ask for) and checks the report, asking for fixes at most twice. The worker shows in its block in the conversation and in the project's sidebar, under the bot's name; you can open it, talk to it and stop it. Once done it leaves the sidebar and opens from its card.
- **Try again** repeats the last message when it got no answer; **Stop and send** interrupts and sends the new one.

On first opening, each older thread is copied into the new history, and the original files stay as they are. What was queued stays queued and goes with your next message; an answer that was being written shows as interrupted and does not run again by itself.

Triggers of a ChatGPT or OpenCode bot only report what arrived, with no tools.

## A bot on an SSH host

With an [SSH host](../remote/ssh.md) registered, the name step has **Where it lives**. A bot created on a host stays there: its folder, memory and conversation are on that machine, and it answers with the chosen engine (Claude Code, Codex or OpenCode), installed and signed in on the host, in its own folder. A turn goes on with Lynx closed or disconnected; when you return, the conversation carries on from where it was, with nothing repeated. A permission or a question waits for you, with no expiry, and shows in the **Inbox**. Its requests are also answered in the **Inbox** detail, and an attached text file is copied to the host.

If the bot's machine does not answer, what you write waits in that conversation's queue as **Waiting for its machine** and goes out by itself when it is back, also after closing Lynx; **×** gives it up. The turn of one of its bots in a channel kept here waits the same way.

A bot on a host has several conversations (the **Conversations** button, as on a local bot), automatic memory (following this computer's setting) and editable settings: name, description, instructions, model, team and memory. The engine and the model come from what the host has installed. The list shows the last message of each one.

Bots created from another computer show up once this one connects to the same host.

**Workers on the host.** Ask for a change and the bot delegates it to a Claude Code, Codex or OpenCode worker on that machine, in a separate worktree or in the project's checkout, and answers when the report arrives, even with Lynx closed. The projects are the ones you registered on that host (the app sends them with each message), and **Settings, Orchestration** on this computer must be on. Its workers show in the conversation as those of a bot on this computer do, with their steps, their result and a button that stops only that one; a question or permission of theirs reaches you, on the card and in the Inbox. The bot's **Work** tab lists what each one is doing and its reports. **Stop** stops the conversation's workers, and so does deleting the conversation or the bot. New worktrees live in `~/.lynx-server/bots/worktrees`.

**Skills and MCP on the host.** The bot's settings have **Skills** and **MCP** as a local bot's do. You pick a skill folder on this computer, review it and it is copied to the host. An MCP server's secrets travel only over SSH and stay on the host in a file only your account reads; the server's command has to exist on the host, and the server is tested there. Under **Permissions**, approval rules make the bot ask before calling protected tools, and the request shows in the chat and in the **Inbox**.

**Projects on the host.** Before delegating into a project or attaching its files, the bot asks for access to it; the card shows in the conversation and, once approved, the bot goes on by itself. You take access back in the bot's settings, under **Projects**. With access, it can also attach to the chat a PNG that already exists in the project (up to 4 MiB).

The Lynx bot of this computer sees the bots of every machine, creates bots and channels on a host and proposes changes to them, with the card here.

**Configuration.** Like a local bot, it reads its own settings, adjusts its instructions and profile without widening its access, and proposes skills, MCP servers or a new bot on the same host. The proposal shows as a card in the conversation and only takes effect once you approve it.

**Background commands.** The bot can leave a command running on the host, such as a development server, and stop it later. The command goes on with Lynx closed and, when it ends, the bot gets the end of its output and answers in the same conversation. As in a chat on this computer, no pattern needs to be allowed. Commands do not get the bot's keys.

**Browser.** A host bot's pages run on the host and show in your Lynx, which has to be connected. The host needs the browser engine: install it from the Browser tab of a project on that host.

**Files and Connections on the host.** The **Files** tab shows and edits the instructions, memory and notes kept on the host. In **Connections**, webhooks are received by the host; the connected accounts (GitHub, Linear, Sentry) are this computer's, granted bot by bot as for a local bot. The sign-in is not copied to the host: when the bot reads an account the request comes to this computer, so Lynx has to be open and connected to the machine. A PR review the bot proposes shows as a card in the conversation and is posted only when you click, with the account on this computer.

For now a bot on a host has no notices while Lynx is closed. Triggers work, changing code included (see [Triggers](triggers.md)).

### Moving a bot

In a bot's settings, **Where it lives** moves a bot of any engine between this computer and a host, or between hosts. The bot has to be stopped and out of channels it shares with other bots. Its folder, memory, conversations, MCP servers (secrets included, over SSH only) with their approval rules, the channels it is alone in and its triggers travel. Triggers arrive off with a new webhook address: point the sender at it before turning them on; a GitHub events trigger coming to this computer has to be set up again, and Lynx tells you which stayed behind. The source is archived only after the destination confirms, and an interrupted move can be repeated or cancelled on the computer that started it. These do not travel: keys, project access, approved commands, and trigger and worker conversations. The next turn starts with a recap of what was said.

## Channels

A channel is a conversation between you and a few bots. Whoever you mention with `@` answers; with no mention, Lynx chooses. Each answer shows the bot's name and avatar, and a bot can hand the turn on by mentioning another. **Stop** ends the whole queue. Older history is copied on first opening, and the original files stay as they are. Channels do not take images.

A channel can also hold [bots of an SSH host](#a-bot-on-an-ssh-host). When they all live on the same machine, the channel and its conversation stay there and go on with Lynx closed. A channel that mixes machines, or bots of this computer with host bots, stays on this computer: host bots answer from their machine, and the channel only moves while Lynx is open and the host is reachable. With **Jev** on, its key goes to the host over SSH along with the message and is kept in a file only your account reads; the next message you send with Jev off removes it.

## Messages between bots

The bots on this computer can call on each other and talk privately, one pair at a time, on any engine. The sender does not wait: it goes on, and the answer comes back to the same conversation (or channel) later.

Each side shows only a marker, without the words: **X → Y** for the sender and **Y ← X** for the receiver. Click it to read the private conversation, live; the back arrow returns. You do not write there, but you answer the permission requests and questions that come up in it, on that screen or in the **Inbox**.

After 10 messages between the two without you, they stop and the pair shows up in the **Inbox**. Write to either of them to let them go on. Deleting a bot deletes its private conversations. A bot gets no access to another bot's memory, conversations or files. Bots on different machines write to each other too: this computer carries the message across and keeps the conversation. With Lynx closed, what a host bot sends to another machine waits on its host and is delivered when you open Lynx. If the receiving machine is out of reach, the message waits on this computer and is sent when it is back.

## Memory

The bot writes what matters to `MEMORY.md` and topics in its folder, and uses it in every thread. Every few answers Lynx also notes new facts (turn this off in **Settings → Bots**).

## Not available in this conversation

Editing and resending a message, branching from it and searching inside the conversation.

## See also

- [Permissions](./permissions.md)
- [Projects](./projects.md)

**Keys.** Under **Keys**, in the bot's settings, you give it API keys (for example `APIFY_TOKEN`). They stay on the bot's machine (this computer, or the host, where they go over SSH), the bot gets them as environment variables, and the screen only shows the names.
