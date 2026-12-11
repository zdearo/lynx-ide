# Lynx bot relay

A separate, self-hosted receiver for signed bot webhooks. Start it on a machine that can receive events, not on the Lynx desktop. The desktop only connects out to read delivery receipts and typed trigger events over HTTPS. The relay itself never sends instructions to bots, starts workers, runs commands, opens URLs, or changes project files. The desktop owns trigger configuration, delivery decisions, and action permissions.

## Run the relay

Python 3.10+ is sufficient; there are no third-party Python packages. Generate a random 32-byte key with `openssl rand -hex 32` and provide it as `LYNX_RELAY_ADMIN_TOKEN` to the relay's service account. Do not commit it, paste it in a conversation, or use it as a webhook signing secret.

```sh
python3 relay.py --listen 127.0.0.1 --port 8921 --database /var/lib/lynx-bot-relay/relay.sqlite
```

For real deliveries, forward an HTTPS origin to this listener through a reverse proxy. Require valid TLS, cap upload size (256 KiB), buffer request bodies, and configure timeouts and rate limiting. Do not expose the plain HTTP listener across the network. Run it as a dedicated, unprivileged user and restrict its data directory and backups: SQLite stores signing secrets and delivery metadata. The desktop stores a separate per-hook control token in its private application data, outside each bot's folder. The relay admin input is not persisted on the desktop.

## Connect a bot

1. In the bot's **Connections** panel, choose **Add connection**, then **Signed custom webhook**, **GitHub → Set up GitHub CI webhook**, or **GitHub → Set up GitHub event webhook**. Enter the relay's HTTPS origin and its administrator key. For GitHub, specify one repository as `owner/repository`. The connection starts paused.
2. Use **Send test** to exercise the relay's signing, routing, and receipt path. It is a synthetic relay-side test, not a test of your external configuration. Copy the URL and signing secret.
3. For GitHub, use the selected repository's **Settings → Webhooks → Add webhook**. Choose `application/json` and paste the URL and secret. The existing CI connection (`github`) subscribes to **Workflow runs** and shows notices for completed runs with conclusion `failure`. The Triggers connection (`github_events`) subscribes to **Pull requests** and **Workflow runs**; it accepts `opened`, `reopened`, `synchronize`, and `ready_for_review` pull requests and failed completed runs. Both are restricted to the configured repository. Creating a relay hook does not install a GitHub App or use your `gh` credentials.
4. For a generic sender, send a JSON object and put the hex HMAC-SHA256 of the exact bytes in the header `X-Hub-Signature-256: sha256=<hex>`. Include a unique event identifier in the JSON when two otherwise identical events must count separately.
5. Select **Enable**. The bot's **Activity** shows valid incoming receipts, and **Recent deliveries** shows tests and receipts. Signed deliveries received while paused are ignored. Rotate a secret to invalidate its previous value and pause the rule until it is retested. Delete the connection from Lynx to remove its relay route and receipts; remove the unused webhook from GitHub separately.

Remove a connection before deleting its bot if you also want to delete the relay endpoint. Recreating a bot with the same name never inherits the old bot’s hook and never contacts the old endpoint.

The relay does not store request bodies, PR descriptions/titles, workflow text, or supplied URLs. Typed events can include bounded Git refs and labels as matching data, never as instructions. Treat the relay as part of your trusted setup. Use only your own relay or one you trust.

## Event feed

The existing `GET /v1/hooks/{id}` receipt endpoint is unchanged and can include synthetic tests. It retains up to 200 receipts per connection. Existing receipts are not converted into trigger events on upgrade.

`GET /v1/hooks/{id}/events?after=<last processed ID>` requires `Authorization: Bearer <control token>` for that specific hook. Neither the admin token nor the signing secret can read the feed. Results have `events`, `replayFloor`, and `latestId`. Events are in ascending numeric ID order, and IDs may skip because they are shared across hooks. Each event includes `id`, `at` (Unix seconds), `event`, `repositoryId`, `repository`, `branch`, `pullRequest`, `headSha`, `draft`, `fork`, `labels`, and `runId`.

- A signed generic sender produces `webhook.received`, without any body-derived fields. A `github_events` hook produces `github.pull_request.<action>` or `github.workflow_run.failed`. The original `github` CI-only hook does not produce trigger events. Tests and paused deliveries never enter the trigger feed.
- A PR event's branch is its base branch; a workflow event's branch is its head branch. Refs are capped at 200 UTF-8 bytes and at most 32 labels of up to 120 UTF-8 bytes are retained. GitHub events with unknown head repository identity are treated as fork events. A PR with an unknown draft state is treated as a draft. Fork/head and draft information are routing facts, not permissions.
- Each hook keeps its newest 200 events and 1,000 fingerprints. Deduplication uses signed body bytes for generic and PR events and signed run ID and attempt for workflow failures. This is bounded deduplication, not a permanent replay ledger. The `X-GitHub-Delivery` header is not trusted for deduplication.
- Start with `after=0`, then persist the last processed event ID as the next cursor. Pages are limited to 96 KiB. `latestId` is the feed head at the time of the read, even if events are on subsequent pages; use it to enable a rule from now rather than replaying history. `replayFloor` is the highest ID pruned for that hook (zero until pruning). If the cursor is below that floor, a gap occurred; earlier events cannot be recovered from the relay. Pause rule processing and surface the gap before choosing to resume from the floor. Nonconsecutive IDs alone do not mean a gap.
- Rotating a hook invalidates the old signature immediately without clearing its history or cursor. Removing a hook removes receipts, events, deduplication fingerprints, and replay state together.

## Tests

```sh
cd services/bot-relay
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest -v test_relay.py
```
