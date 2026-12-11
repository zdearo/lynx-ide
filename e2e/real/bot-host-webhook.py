#!/usr/bin/env python3
"""Exercise the native direct webhook without a desktop, relay, or provider credentials."""

import hashlib
import hmac
import json
import os
import pathlib
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import uuid


if sys.platform != "linux" or os.geteuid() == 0:
    print("Skipped: requires an unprivileged Linux user.")
    sys.exit(0)
if len(sys.argv) != 2:
    sys.exit("Usage: python3 e2e/real/bot-host-webhook.py /absolute/path/to/lynx-ide")

exe = pathlib.Path(sys.argv[1]).resolve(strict=True)
with tempfile.TemporaryDirectory() as tmp:
    root = pathlib.Path(tmp).resolve()
    owner = uuid.uuid4().hex
    home = root / "provider-home"
    (home / ".claude").mkdir(parents=True, mode=0o700)
    home.chmod(0o700)
    bot = root / "bots" / "reporter"
    bot.mkdir(parents=True, mode=0o700)
    bot.parent.chmod(0o700)
    (bot / "bot.json").write_text(json.dumps({
        "name": "Reporter", "provider": "claude", "model": "fixture-model",
    }))
    (bot / "INSTRUCTIONS.md").write_text("Fixture owner instructions.")
    (bot / ".connections-owner").write_text(owner)

    def private(name, data):
        path = root / name
        path.write_text(json.dumps(data))
        path.chmod(0o600)
        return path

    private("headless-profile.json", {
        "version": 1, "instance": uuid.uuid4().hex, "bots": {"reporter": owner},
    })
    private("bot-execution-policy.json", {"reporter": {"mode": "worktree", "hosts": [], "once": {}}})
    config = private("webhook.json", {
        "name": "Signed report", "instructions": "Report deployment status, no tools.",
        "publicOrigin": "https://hooks.example.test",
        "webhookPayload": {
            "filters": [{"path": "/kind", "op": "equals", "value": {"kind": "string", "value": "deployment"}}],
            "contextPaths": ["/status"],
        },
    })
    fake = root / "claude-fixture"
    fake.write_text(r"""#!/usr/bin/python3
import json, os, pathlib, sys
a=sys.argv
def arg(k): return a[a.index(k) + 1]
assert arg('--tools') == '' and arg('--disallowedTools') == '*'
assert json.loads(pathlib.Path(arg('--mcp-config')).read_text())['mcpServers'] == {}
assert "Report deployment status, no tools." in a[2]
assert "do-not-send" not in a[2]
event = json.loads(a[2].split("Event facts (JSON data):\n", 1)[1])
assert event["webhookContext"] == {"/status": "ready"}
with (pathlib.Path(os.environ["HOME"]) / "call-count").open("a") as out:
    out.write("called\n")
print(json.dumps({'type':'result','subtype':'success','is_error':False,'result':'Report completed.'}))
""")
    fake.chmod(0o700)
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    env = dict(os.environ, LYNX_BOT_WEBHOOK_PORT=str(port))
    common = ["--profile", str(root), "--claude", str(fake)]
    setup = subprocess.run(
        [str(exe), "--bot-host", "webhook", *common, "--bot", "reporter", "--config", str(config)],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, text=True, timeout=10, check=True,
    )
    local = setup.stdout.split("Local URL: ", 1)[1].splitlines()[0]
    secret = setup.stdout.split("Signing secret (shown once): ", 1)[1].strip()
    assert len(secret) == 64
    assert local.startswith(f"http://127.0.0.1:{port}/hooks/")
    assert "https://hooks.example.test/hooks/" in setup.stdout
    db = root / "bot-triggers.sqlite"
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    stamp = int(time.time())

    def send(obj, signer=secret, *, timestamp=stamp):
        data = json.dumps(obj).encode()
        signed = str(timestamp).encode() + b"." + data
        signature = hmac.new(signer.encode(), signed, hashlib.sha256).hexdigest()
        req = urllib.request.Request(local, data=data, headers={
            "Content-Type": "application/json",
            "X-Lynx-Timestamp": str(timestamp),
            "X-Hub-Signature-256": "sha256=" + signature,
        })
        try:
            with client.open(req, timeout=2) as response:
                return response.status
        except urllib.error.HTTPError as error:
            return error.code

    cmd = [str(exe), "--bot-host", "serve", *common]

    def wait_ready(process):
        for _ in range(100):
            if process.poll() is not None:
                raise AssertionError(f"Host exited early: {process.stderr.read()}")
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=0.05):
                    return
            except OSError:
                time.sleep(0.05)
        raise AssertionError("Host never opened its local receiver")

    delivery = {
        "kind": "deployment", "event_id": "deploy-42", "status": "ready",
        "private": "do-not-send",
    }
    for restart in (False, True):
        p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, env=env)
        try:
            wait_ready(p)
            if not restart:
                assert send(delivery, "wrong") == 401
                assert send({"kind": "other", "status": "do-not-send"}) == 202
                assert send(delivery) == 202
            # Renew the HMAC after a restart without turning the same delivery into new work.
            assert send(delivery, timestamp=stamp + (2 if restart else 1)) == 200
            done = None
            for _ in range(100):
                with sqlite3.connect(db) as c:
                    done = c.execute("SELECT status, conversation FROM jobs").fetchall()
                if done and done[0][0] != "running" and done[0][0] != "queued":
                    break
                time.sleep(0.05)
            assert len(done) == 1 and done[0][0] == "succeeded", done
            assert done[0][1].startswith("bot:reporter:auto-")
            assert (home / "call-count").read_text().splitlines() == ["called"]
        finally:
            p.terminate()
            p.communicate(timeout=5)
    print("PASS: headless setup, signed HTTP, filters and redaction, persisted conversation and deduplication across restart.")
