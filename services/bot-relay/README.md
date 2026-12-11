# Lynx bot relay

A separate, self-hosted receiver for signed bot webhooks. Start it on a machine that can receive events, not on the Lynx desktop. The desktop only connects out to read delivery receipts over HTTPS. The first supported action is **show a notice in the bot’s Activity**. External events cannot instruct the bot, start a worker, run commands, open URLs, or change files.

## Run the relay

Python 3.10+ is sufficient; there are no third-party Python packages. Generate a random 32-byte key with `openssl rand -hex 32` and provide it as `LYNX_RELAY_ADMIN_TOKEN` to the relay's service account. Do not commit it, paste it in a conversation, or use it as a webhook signing secret.

```sh
python3 relay.py --listen 127.0.0.1 --port 8921 --database /var/lib/lynx-bot-relay/relay.sqlite
```

For real deliveries, forward an HTTPS origin to this listener through a reverse proxy. Require valid TLS, cap upload size (256 KiB), buffer request bodies, and configure timeouts and rate limiting. Do not expose the plain HTTP listener across the network. Run it as a dedicated, unprivileged user and restrict its data directory and backups: SQLite stores signing secrets and delivery metadata. The desktop stores a separate per-hook control token in its private application data, outside each bot's folder. The relay admin input is not persisted on the desktop.

## Connect a bot

1. In the bot's **Connections** panel, choose **Add connection**, then **Signed custom webhook** or **GitHub → Set up GitHub CI webhook**. Enter the relay's HTTPS origin and its administrator key. For GitHub, specify one repository as `owner/repository`. The connection starts paused.
2. Use **Send test** to exercise the relay's signing, routing, and receipt path. It is a synthetic relay-side test, not a test of your external configuration. Copy the URL and signing secret.
3. For GitHub, use the selected repository's **Settings → Webhooks → Add webhook**. Choose `application/json` and the **Workflow runs** event. Paste the URL and secret. The only live GitHub events accepted are completed runs with conclusion `failure` for the configured repository. Creating the Lynx connection does not install a GitHub App or use your `gh` credentials.
4. For a generic sender, send a JSON object and put the hex HMAC-SHA256 of the exact bytes in the header `X-Hub-Signature-256: sha256=<hex>`. Include a unique event identifier in the JSON when two otherwise identical events must count separately.
5. Select **Enable**. The bot's **Activity** shows valid incoming receipts, and **Recent deliveries** shows tests and receipts. Signed deliveries received while paused are ignored. Rotate a secret to invalidate its previous value and pause the rule until it is retested. Delete the connection from Lynx to remove its relay route and receipts; remove the unused webhook from GitHub separately.

Remove a connection before deleting its bot if you also want to delete the relay endpoint. Recreating a bot with the same name never inherits the old bot’s hook and never contacts the old endpoint.

The relay does not store bodies, external text, or supplied URLs. Within its bounded history it ignores repetitions of the same signed bytes; it retains up to 200 receipts per connection, and Lynx mirrors the most recent 50. Treat the relay as part of your trusted setup. Use only your own relay or one you trust.

## Tests

```sh
cd services/bot-relay
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest -v test_relay.py
```
