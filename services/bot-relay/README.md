# Lynx bot relay

A separate, self-hosted receiver for signed bot webhooks. Start it on a machine that can receive events, not on the Lynx desktop. The desktop only connects out to read delivery receipts and typed trigger events over HTTPS. The relay itself never sends instructions to bots, starts workers, runs commands, opens URLs, or changes project files. The desktop owns trigger configuration, delivery decisions, and action permissions.

## Run the relay

Python 3.10+ is sufficient; there are no third-party Python packages. Deploy `relay.py` and `webhook_projection.py` together. Generate a random 32-byte key with `openssl rand -hex 32` and provide it as `LYNX_RELAY_ADMIN_TOKEN` to the relay's service account. Do not commit it, paste it in a conversation, or use it as a webhook signing secret.

```sh
python3 relay.py --listen 127.0.0.1 --port 8921 --database /var/lib/lynx-bot-relay/relay.sqlite
```

For real deliveries, forward an HTTPS origin to this listener through a reverse proxy. Require valid TLS, cap upload size (256 KiB), buffer request bodies, and configure timeouts and rate limiting. The relay allows up to 16 connections in progress and sends `503` with `Retry-After` when it cannot accept another. One 10-second read deadline covers the request line, headers, and complete body, including the HTTP parser's buffered reads. Do not expose the plain HTTP listener across the network. Run it as a dedicated, unprivileged user and restrict its data directory and backups: SQLite stores signing secrets and delivery metadata. The desktop stores a separate per-hook control token in its private application data, outside each bot's folder. The relay admin input is not persisted on the desktop.

## Connect a bot

1. In the bot's **Connections** panel, choose **Add connection**, then **Signed custom webhook**, **GitHub → Set up GitHub CI webhook**, or **GitHub → Set up GitHub event webhook**. Enter the relay's HTTPS origin and its administrator key. For GitHub, specify one repository as `owner/repository`. The connection starts paused.
2. Use **Send test** to exercise the relay's signing, routing, and receipt path. It is a synthetic relay-side test, not a test of your external configuration. Copy the URL and signing secret.
3. For GitHub, use the selected repository's **Settings → Webhooks → Add webhook**. Choose `application/json` and paste the URL and secret. The existing CI connection (`github`) subscribes to **Workflow runs** and shows notices for completed runs with conclusion `failure`. The Triggers connection (`github_events`) subscribes to **Pull requests** and **Workflow runs**; it accepts `opened`, `reopened`, `synchronize`, and `ready_for_review` pull requests and failed completed runs. Both are restricted to the configured repository. Creating a relay hook does not install a GitHub App or use your `gh` credentials.
4. For a new generic sender, send a JSON object and set `X-Lynx-Timestamp` to the current Unix time in seconds (1–12 ASCII digits, up to five minutes of clock skew). Set `X-Hub-Signature-256: sha256=<hex>` to the hex HMAC-SHA256 of the timestamp, a single ASCII dot, and the exact body bytes, using the signing secret as the key. Set an optional top-level `event_id` to a stable string of 1–128 ASCII letters, digits, or `._:-`. Use a distinct ID per real event and reuse it on every retry, including when signing with a fresh timestamp. Without an ID, only identical timestamp and body pairs deduplicate.
5. Select **Enable**. The bot's **Activity** shows valid incoming receipts, and **Recent deliveries** shows tests and receipts. Signed deliveries received while paused are ignored. Rotate a secret to invalidate its previous value and pause the rule until it is retested. Delete the connection from Lynx to remove its relay route and receipts; remove the unused webhook from GitHub separately.

Remove a connection before deleting its bot if you also want to delete the relay endpoint. Recreating a bot with the same name never inherits the old bot’s hook and never contacts the old endpoint.

### Upgrade existing generic senders

Upgrading the relay preserves existing generic hooks on signing version 1 (HMAC of the body alone). New generic hooks use version 2 (timestamp plus body). When ready to update a legacy sender, rotate its secret, set up the timestamped signature with the new secret, test, and re-enable the hook. Rotation does not replay old deliveries. Version 2 never accepts a legacy signature. GitHub hooks always use their normal body-only signing. The create, receipt, and rotate responses expose the effective `signingVersion`.

The relay does not store raw request bodies, PR descriptions/titles, workflow text, or GitHub-supplied URLs. A generic hook can opt in to retaining named, bounded scalar fields in a trigger's own projection. Typed event fields are data, never instructions. Treat the relay as part of your trusted setup. Use only your own relay or one you trust.

## Event feed

The existing `GET /v1/hooks/{id}` receipt endpoint is unchanged and can include synthetic tests. It retains up to 200 receipts per connection. Existing receipts are not converted into trigger events on upgrade.

`GET /v1/hooks/{id}/events?after=<last processed ID>` requires `Authorization: Bearer <control token>` for that specific hook. Neither the admin token nor the signing secret can read the feed. Results have `events`, `replayFloor`, and `latestId`. Events are in ascending numeric ID order, and IDs may skip because they are shared across hooks. Each event includes `id`, `at` (Unix seconds), `event`, `repositoryId`, `repository`, `branch`, `pullRequest`, `headSha`, `draft`, `fork`, `labels`, and `runId`.

- A signed generic sender produces `webhook.received`, without any body-derived fields in its default feed. A `github_events` hook produces `github.pull_request.<action>` or `github.workflow_run.failed`. The original `github` CI-only hook does not produce trigger events. Tests and paused deliveries never enter the trigger feed.
- A PR event's branch is its base branch; a workflow event's branch is its head branch. Refs are capped at 200 UTF-8 bytes and at most 32 labels of up to 120 UTF-8 bytes are retained. GitHub events with unknown head repository identity are treated as fork events. A PR with an unknown draft state is treated as a draft. Fork/head and draft information are routing facts, not permissions.
- Each hook keeps its newest 200 events and 1,000 fingerprints. Deduplication uses a hash of the signed event ID or signed message for generic events, signed body bytes for PR events, and signed run ID and attempt for workflow failures. This is bounded deduplication, not a permanent replay ledger. The `X-GitHub-Delivery` header is not trusted for deduplication.
- Start with `after=0`, then persist the last processed event ID as the next cursor. Pages are limited to 96 KiB. `latestId` is the feed head at the time of the read, even if events are on subsequent pages; use it to enable a rule from now rather than replaying history. `replayFloor` is the highest ID pruned for that hook (zero until pruning). If the cursor is below that floor, a gap occurred; earlier events cannot be recovered from the relay. Pause rule processing and surface the gap before choosing to resume from the floor. Nonconsecutive IDs alone do not mean a gap.
- Rotating a hook invalidates the old signature immediately without clearing its history or cursor. Removing a hook removes receipts, events, deduplication fingerprints, and replay state together.

### Optional per-rule generic webhook payload

Update the relay and Lynx together before enabling a trigger that uses payload fields. Rules without field selections keep using the original feed and still work with older relays. Enabling a projected rule on an older relay fails closed; it does not fall back to an unfiltered rule.

Lynx registers **only** selected paths, filter comparisons, and the rule's activation revision through the hook's authenticated control API. The relay verifies the signature before reading JSON, evaluates every filter, and for matching deliveries keeps only explicitly selected scalar values for that rule and revision. Another rule on the same hook never reads those values, and the default feed is unchanged. Filter-only values from events are not retained. Historic deliveries are not projected on registration; signed retries still deduplicate across revisions.

Paths are JSON Pointers (such as `/deploy/status` or `/items/0/id`); the client can derive them from a local JSON example. Each rule supports at most 8 filters and 12 context paths, each up to 160 UTF-8 bytes and 10 segments. Comparisons are typed; a missing or nonscalar value matches neither Equals nor Does not equal, while Exists also matches explicit null, arrays and objects. Context omits missing values, nested objects and arrays, strings larger than 512 UTF-8 bytes, and numbers outside JavaScript's safe numeric range. Do not select credentials or private data unnecessarily.

Pausing, editing or removing a rule stops new local runs immediately. Lynx then revokes the precise projection revision and the relay removes its retained context. During a relay outage the UI shows pending cleanup and Lynx retries; until acknowledged, the remote projection may still receive selected fields, but a locally paused revision cannot consume them. This does not erase past runs already saved on Lynx or after provider delivery.

## Tests

```sh
cd services/bot-relay
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest -v test_relay.py
```
