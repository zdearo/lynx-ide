---
title: Triggers
description: Wake a bot from GitHub events or signed webhooks, and understand the local receiver and the scope of each turn.
order: 2
icon: zap
---

# Triggers

A trigger receives an event from a [connection](./connectors.md) and the bot decides how to carry out the instruction you wrote. It is not a PR review workflow. Every run shows up in **Work**, with the conversation the bot opened, and an event never becomes a Team task on its own.

With the official GitHub app, the normal repository grant already lets an active PR trigger post a comment following your instructions, with no key on the runner. The publisher setup further down is only for legacy installs.

## Set up

1. In **Connections**, create the source: **Pull requests and failed workflows**, **Failed workflow alerts** or **Signed custom webhook**. Test and enable it.
2. In **Bot → Configuration → Triggers → New trigger**, choose the connection type and, if there is more than one source, which one. Select at least one event, set filters and write the instructions.
3. Save, then enable the trigger. A new trigger starts paused; **editing pauses it again** until you enable it. Enabling does not reprocess earlier events.
4. Follow the queue, progress and conversation in **Work**.

GitHub events: PR opened, reopened, updated, ready for review, and workflow failed. Filters: branch, label and ignore drafts. Type `/` or `skill://` in the instructions to cite up to four skills enabled on the bot; this grants no new permissions.

Limits: 24 rules per bot. If a rule's queue is full, the delivery gets `503` with no receipt and no partial jobs written, and the sender should retry.

Example: a PR to `main` with the `review` label: “Read the changed files. If there is a behavior problem, explain the impact and propose a line comment. Do not invent test results.” A second trigger can take only CI failures and ask for a summary in Work.

## What starts by itself

A trigger only starts by itself when whoever caused the event (the `sender` of the payload GitHub signed) has write access to the repository, checked through your `gh`. Everything else waits in the **Inbox** until you choose **Run** or **Dismiss**: a sender without write access or one `gh` cannot confirm, **fork** events, and generic webhooks, which do not say who sent them. Running a fork event from the Inbox still allows no tests and no code change.

When there is nothing new, the run leaves no conversation and no notice.

## Code changes

On a GitHub event, the bot may ask for **one** code change per run. Lynx makes a new worktree and branch in the project whose `origin` is the event's repository and opens a Claude Code conversation there, which shows in the project and never runs in YOLO, even if your launch mode is that:

- editing files of the worktree is free;
- every command, every network access and reading `.env` or other secrets asks, and the request waits in the Inbox;
- your Claude settings, hooks, skills and MCP servers, and the repository's, are not loaded, so they allow nothing;
- the restriction lasts as long as the conversation, your own messages included, and it cannot switch agents.

That conversation does not use Lynx's tools and its result does not go back to the bot. The question is Claude Code's: approve only what you read.

## Local receiver

The runner receives every webhook at `POST /hooks/<id>` on `http://127.0.0.1:47180`. The listener only starts when a connection is configured (or during the initial test). If the port is busy, set `LYNX_BOT_WEBHOOK_PORT` before starting Lynx. There is no relay, polling or automatic tunnel.

To receive from outside, publish **only the webhook route** through your own HTTPS tunnel or proxy, without changing the body or the signature and timestamp headers. **Public HTTPS origin** (an optional global preference) only builds the public URL to copy; it publishes nothing. Lynx must be running, or run the runner on an always-on host. An SSH worktree does not move the bot or the URL.

### Signature and delivery

Send a JSON object up to 256 KiB with `Content-Type: application/json`. New connections use signature v2:

- `X-Lynx-Timestamp`: Unix seconds, five-minute tolerance.
- `X-Hub-Signature-256: sha256=<hex>`: HMAC-SHA256 of `<timestamp>.<original JSON body>`, using the secret shown as text.
- Optional `event_id` in the JSON: 1 to 128 characters (ASCII letters, digits, `.`, `_`, `-`, `:`). Keep the same ID when resending the same event. Without it, deduplication applies to the same timestamp and the same bytes. There are 1,000 receipts per source.

Older local connections sign the body only. To migrate: make the sender send the timestamp, **rotate the secret**, update the sender, test and re-enable. GitHub uses its own signature over the raw body; a signed `ping` gets `200` and creates no work.

| Response | Meaning                                                                                        |
| -------- | ---------------------------------------------------------------------------------------------- |
| `202`    | Receipt and all jobs were saved (the bot has not finished yet)                                 |
| `200`    | Duplicate, or ignored event (other repository, unaccepted action, non-failed workflow, `ping`) |
| `204`    | Internal test or paused connection                                                             |
| `503`    | Queue full; retry later                                                                        |

The body and headers are not stored; only the selected context fields enter the job. If the runner is off, the delivery does not arrive.

Connections from the former relay are marked as old and receive nothing: remove them, create a local one and update the sender. Triggers that pointed to it stay paused until you pick the new source.

## Custom webhook fields

On a **Webhook** connection, open **Webhook payload**:

- **Example**: paste a JSON to pick fields by name (it is neither saved nor sent). **Continue without example** lets you type JSON Pointers, such as `/deploy/status`.
- **Filters**: every condition must match. Equals and Does not equal compare typed values, without turning text into numbers or booleans; a missing field matches neither. Exists accepts present fields, even `null`, objects or arrays.
- **Context**: only the scalar fields the bot should receive. Using a field in a filter does not add it to the context.
- **Preview**: shows separately whether the trigger would run and what the bot would receive.

The bot receives the scalars as event data, separate from your instruction, and they grant no access to tools or projects. Editing or pausing a trigger that has fields immediately discards what was pending, locally.

## Turn scope

A trigger turn has narrower tools than a normal chat: it does not inherit folders, machine commands, the browser, custom MCP or Team orchestration. It can use read connectors already granted. To read a PR, GitHub must be granted for the **same repository** as the event; the PR number and commit come from the event.

Publishing and testing are separate authorizations and start off. Lynx only publishes a **COMMENT** review, tied to the commit, with line comments valid in the diff. If publishing is not confirmed, check the PR before retrying: there is no automatic resend.

### Legacy installs: runner authority

The process reads `bot-trigger-authority.json`, next to the profile's `bots` folder. It is private to the runner's owner, outside every bot folder; on Linux, mode `0600`. Never put it, or the private key, in a repository or a skill.

```json
{
  "checks": [
    {
      "name": "backend",
      "bot": "lume",
      "sourceId": "<id of the active webhook in Lynx>",
      "repositoryId": 123,
      "profile": {
        "projectId": "<id of the project registered in Lynx>",
        "worktree": "<absolute path of the registered local checkout>",
        "argv": ["cargo", "test", "--workspace", "--offline"]
      }
    }
  ],
  "publishers": [
    {
      "bot": "lume",
      "sourceId": "<id of the active webhook in Lynx>",
      "repositoryId": 123,
      "installationId": 456,
      "appId": 789,
      "privateKeyFile": "/private/path/outside/the/bots/github-app.pem"
    }
  ]
}
```

Publishing needs a GitHub App installed on the repository with **Pull requests: write** and **Contents: read**. The test profile runs the fixed `argv` in a throwaway copy of the exact commit's tracked files, on Linux with Bubblewrap, without `.git`, untracked files, personal config or credentials. The runner refuses forks, a missing SHA, a checkout from another scope and missing isolation. The Git object must **already be** in the registered checkout (no automatic fetch), and there are no CPU, RAM or disk limits: use code and a host you control.

## Triggers of a bot on a host

A [bot on an SSH host](overview.md) receives and runs its triggers on the host itself, with Lynx closed. In its settings, **Webhooks on this host** creates the receiver (GitHub, typing `owner/repository`, or generic) and **Triggers** creates the rule, which may link the bot's skills. The receiver listens on the host's loopback only: point your own tunnel at it. The same rules decide what starts by itself; the rest waits in the **Inbox** (refreshed every minute, with the host connected). Each run stays outside the conversations. A Claude bot has the same tools as a run on this computer: it reads the event and the PR (with the host's `gh`), runs the test profile configured on the host (`~/.lynx-server/bots/bot-trigger-authority.json`, on a checkout registered there) and publishes the review with a GitHub App configured in that file, when the rule allows it. ChatGPT and OpenCode bots only report. **Changing code** creates a new worktree and branch in the project registered on that host whose `origin` is the event's repository, and a Claude Code conversation that asks before commands, network and secrets; it shows on this computer among the project's conversations, where you answer it. With the computer off, the agent works until it needs you and the conversation appears when it is back. The bot's **connected accounts** stay on this computer: a run reads accounts and the PR and publishes comments through them, with Lynx open and connected. While it is away, the runs of a bot with accounts wait in the queue. After the host reboots, the service returns only when a Lynx connects.

## Linux service without a desktop

```sh
lynx-ide --bot-host serve --profile /absolute/path/private-profile --claude /absolute/path/claude
```

It uses a separate profile, provisioned by the host administrator and owned by an unprivileged account, with `bots`, `provider-home/.claude`, `headless-profile.json` (version 1) and the signed connection with its rule. The Claude account must be set up on that machine. Do not use the same profile on the desktop while the service runs.

**Current limit:** the service has no Inbox and checks no sender; it only runs generic report triggers with Claude, without tool calls: no GitHub review, publishing, tests or Team.

To add a webhook to a bot already enrolled, stop the service and create a private file (`0600`):

```json
{
  "name": "Report deploys",
  "instructions": "Summarize the status of the deploy received.",
  "publicOrigin": "https://hooks.example.com",
  "webhookPayload": {
    "filters": [
      {
        "path": "/kind",
        "op": "equals",
        "value": { "kind": "string", "value": "deploy" }
      }
    ],
    "contextPaths": ["/status"]
  }
}
```

```sh
lynx-ide --bot-host webhook --profile /absolute/path/private-profile \
  --claude /absolute/path/claude --bot bot-name --config /private/path/webhook.json
```

The command tests the loopback, writes the connection and trigger, and shows the secret once: run it in a private terminal. Then start `serve` again on the same port and set up the public forwarding. For 24/7, run `serve` under a supervisor with automatic restart.

## See also

- [Connectors](./connectors.md)
- [Permissions](./permissions.md)
