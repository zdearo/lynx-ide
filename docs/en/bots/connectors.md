---
title: Connectors
description: Connect GitHub, Linear, Sentry and signed webhooks, and decide what each bot can use.
order: 1
icon: plug
---

# Connectors

Connecting an account and giving a bot access are two separate steps. Signing in never grants anything to any bot.

## Connect and grant

1. In **Settings → Connections**, connect GitHub, Linear or Sentry once per Lynx profile.
2. In **Bot → Connections → Add connection**, choose what that bot can use. If the account does not exist yet, you can connect it from there; the bot still gets no access automatically.
3. Grant it (**Grant to this bot**) and, for GitHub, pick the repository.

Each bot needs its own grant. **Revoke from this bot** removes only that bot's grant.

| Connector             | What the bot can query                                                 | How to connect                                                                                         |
| --------------------- | ---------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| GitHub                | Open PRs, recent CI runs and checks in the granted repositories        | Official Lynx app: authorize in the browser, copy the code shown and paste it into **Connection code** |
| Linear                | Search and read issues the account can see in the authorized workspace | Sign in through Linear's official MCP; `read` scope only. No project or team filter                    |
| Sentry                | Organizations and issues the account can access                        | Sign in through Sentry's official MCP; read-only. No project filter                                    |
| Signed custom webhook | Signed notices in the bot's Activity                                   | Create it in **Connections**, copy the local URL and secret, test, enable and forward the route        |

Connectors never give access to workers, projects or channels.

## GitHub

- Add each repository separately. The default is **Read only**; **Allow PR review comments** is optional and per repository.
- In direct chat, tools use the exact identifier shown by `bot_connector_list` when there is more than one repository. A [trigger](./triggers.md) uses the repository of its own event.
- With comments allowed, the bot posts a comment-type review after you confirm that specific comment, or through an active trigger. It never approves, merges or pushes.
- New connections require the official app (a separate service; the distribution ships only `LYNX_OFFICIAL_GITHUB_BROKER_URL`). Legacy accounts stay read-only: to migrate, remove the account and connect through the official app.
- Never paste tokens, Client Secrets or keys into Lynx.

## Remove an account

**Remove account from Lynx** deletes the sign-in and every grant that uses it, for all bots in the profile. [Triggers](./triggers.md) that depended on those grants stop running.

- GitHub: Lynx tries to end the session on the official service. To revoke the OAuth grant, open https://github.com/settings/applications, go to **Authorized GitHub Apps** and use **Revoke**.
- Linear and Sentry: Lynx tries to revoke the tokens at the provider and tells you whether it was accepted. Without confirmation the account is still removed from Lynx and you can revoke it in the provider's settings.

## Webhooks that feed Activity

| Type                                   | Purpose                                                                         |
| -------------------------------------- | ------------------------------------------------------------------------------- |
| **Pull requests and failed workflows** | GitHub events that fire triggers; needs a repository already granted to the bot |
| **Failed workflow alerts**             | CI notices in Activity only, no account                                         |
| **Signed custom webhook**              | Signed JSON from another service                                                |

All are received by the local receiver on `127.0.0.1`. The last two only record notices: they do not start a bot reply, send data to the model or run commands. To receive from outside, publish the route through your own HTTPS tunnel or proxy (see [Triggers](./triggers.md#local-receiver)).

**Reusing a receiver.** In **Pull requests and failed workflows**, if another bot in the same profile already has a receiver for the repository, you can reuse its URL and keep triggers and filters separate, without registering another webhook on GitHub. This works only on the same host; it creates no tunnel, domain or relay.

- Rotation, testing, pausing and removal of the receiver live on the original connection. Removing one bot's link does not remove the receiver.
- Removing that bot's original access, or disconnecting the account, disables the links that depend on it. If you grant access again, set the link up again: old triggers do not resume on their own.
- Connections from the former relay show as inert. Remove them, create the local version and update the sender's webhook with the new URL and secret.

## See also

- [Triggers](./triggers.md)
- [Permissions](./permissions.md)
