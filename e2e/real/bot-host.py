#!/usr/bin/env python3
"""Smoke-test the compiled Linux host mode with disposable loopback fixtures.

Usage: python3 e2e/real/bot-host.py /absolute/path/to/lynx-ide
No provider account, network service, or desktop profile is touched.
"""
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

if not sys.platform.startswith("linux") or os.geteuid() == 0:
    print("Skipped: bot host mode intentionally requires an unprivileged Linux account.")
    sys.exit(0)
if len(sys.argv) != 2:
    sys.exit("Usage: python3 e2e/real/bot-host.py /absolute/path/to/lynx-ide")
exe = pathlib.Path(sys.argv[1]).resolve(strict=True)
with tempfile.TemporaryDirectory() as tmp:
    root = pathlib.Path(tmp).resolve()
    host = uuid.uuid4().hex
    owner = uuid.uuid4().hex
    registered = uuid.uuid4().hex
    unsupported_rule = uuid.uuid4().hex
    unsupported_job = uuid.uuid4().hex
    source = uuid.uuid4().hex
    bot = root / "bots" / "reporter"
    home = root / "provider-home"
    (home / ".claude").mkdir(parents=True, mode=0o700)
    home.chmod(0o700)
    bot.mkdir(parents=True, mode=0o700)
    bot.parent.chmod(0o700)
    (bot / "bot.json").write_text(json.dumps({"name": "Reporter", "provider": "claude", "model": "fixture-model"}))
    (bot / "INSTRUCTIONS.md").write_text("Owner instructions.")
    (bot / ".connections-owner").write_text(owner)
    def private(file, data):
        path = root / file
        path.write_text(json.dumps(data))
        path.chmod(0o600)
    private("headless-profile.json", {"version": 1, "instance": host, "bots": {"reporter": owner}})
    private("bot-execution-policy.json", {"reporter": {"mode": "worktree", "hosts": [], "once": {}}})
    fake = root / "claude-fixture"
    fake.write_text("""#!/usr/bin/python3
import json, os, pathlib, sys
a=sys.argv
def arg(k):
    return a[a.index(k) + 1]
assert arg('--tools') == '' and arg('--disallowedTools') == '*'
assert arg('--setting-sources') == '' and arg('--model') == 'fixture-model'
assert '--safe-mode' in a and '--allowedTools' not in a and '--add-dir' not in a
assert json.loads(pathlib.Path(arg('--mcp-config')).read_text())['mcpServers'] == {}
assert 'Owner instructions.' in pathlib.Path(arg('--system-prompt-file')).read_text()
assert 'Signed event fixture, summarize only.' in a[2]
assert 'must-not-reach-provider' not in a[2]
assert 'DISPLAY' not in os.environ and 'SSH_AUTH_SOCK' not in os.environ
h=pathlib.Path(os.environ['HOME'])
assert os.environ['CLAUDE_CONFIG_DIR'] == str(h / '.claude')
with (h / 'call-count').open('a') as out: out.write('called\\n')
print(json.dumps({'type':'stream_event','event':{'delta':{'type':'text_delta','text':'Report'}}}))
print(json.dumps({'type':'result','subtype':'success','is_error':False,'result':'System report completed.'}))
""")
    fake.chmod(0o700)
    secret = "a" * 64
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    local_url = f"http://127.0.0.1:{port}/hooks/{source}"
    private("bot-connections.json", [{
        "bot":"reporter", "incarnation":owner, "token":secret, "generation":0,
        "view":{"id":source, "relay":"", "url":local_url, "localUrl":local_url,
            "kind":"generic", "repo":"", "signingVersion":2,
            "enabled":True, "tested":True,"recent":[]},
    }])
    db = root / "bot-triggers.sqlite"
    with sqlite3.connect(db) as c:
        c.executescript("""
            CREATE TABLE rules (
                id TEXT PRIMARY KEY, bot TEXT, owner TEXT, config TEXT,
                revision TEXT, enabled INTEGER, cursor INTEGER
            );
            CREATE TABLE jobs (
                id TEXT PRIMARY KEY, rule TEXT, bot TEXT, owner TEXT,
                revision TEXT, sequence INTEGER, event TEXT, at INTEGER,
                status TEXT, conversation TEXT, detail TEXT, UNIQUE(rule, sequence)
            );
        """)
        cfg = {
            "name": "Signed report",
            "sourceId": source,
            "events": ["webhook.received"],
            "ignoreDrafts": False,
            "instructions": "Signed event fixture, summarize only.",
        }
        c.execute(
            "INSERT INTO rules VALUES(?,?,?,?,?,1,0)",
            (registered, "reporter", owner, json.dumps(cfg), uuid.uuid4().hex),
        )
        revision = uuid.uuid4().hex
        c.execute(
            "INSERT INTO rules VALUES(?,?,?,?,?,1,0)",
            (
                unsupported_rule, "reporter", owner,
                json.dumps(dict(cfg, skill="fixture-skill")), revision,
            ),
        )
        event = {"id": 1, "at": 1, "event": "webhook.received", "draft": False, "fork": False, "labels": []}
        c.execute(
            "INSERT INTO jobs VALUES(?,?,?,?,?,1,?,1,'queued',NULL,NULL)",
            (unsupported_job, unsupported_rule, "reporter", owner, revision, json.dumps(event)),
        )
    db.chmod(0o600)
    env = dict(os.environ, DISPLAY="unused", SSH_AUTH_SOCK=tmp + "/do-not-inherit", LYNX_BOT_WEBHOOK_PORT=str(port))
    cmd = [str(exe), "--bot-host", "serve", "--profile", str(root), "--claude",str(fake)]
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
    try:
        for _ in range(100):
            if p.poll() is not None:
                raise AssertionError(f"Host exited early: {p.communicate(timeout=1)!r}")
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=0.05):
                    break
            except OSError:
                time.sleep(0.05)
        else:
            raise AssertionError("Host never opened its local receiver")
        client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        def send(obj, timestamp):
            data = json.dumps(obj).encode()
            signed = str(timestamp).encode() + b"." + data
            signature = hmac.new(secret.encode(), signed, hashlib.sha256).hexdigest()
            req = urllib.request.Request(local_url, data=data, headers={
                "Content-Type": "application/json",
                "X-Lynx-Timestamp": str(timestamp),
                "X-Hub-Signature-256": "sha256=" + signature,
            })
            try:
                with client.open(req, timeout=2) as response:
                    return response.status
            except urllib.error.HTTPError as error:
                return error.code
        stamp = int(time.time())
        delivery = {"event_id": "host-1", "note": "must-not-reach-provider"}
        assert send(delivery, stamp) == 202
        assert send(delivery, stamp + 1) == 200, "the same delivery must not run twice"
        done = None
        for _ in range(100):
            time.sleep(.1)
            if p.poll() is not None:
                raise AssertionError(f"Host exited early: {p.communicate(timeout=1)!r}")
            with sqlite3.connect(db) as c:
                done = c.execute(
                    "SELECT status, conversation, detail FROM jobs WHERE rule = ?",
                    (registered,),
                ).fetchone()
            if done and done[0] not in ("queued", "running"): break
        assert done and done[0] == "succeeded" and done[1].startswith("bot:reporter:auto-"), done
        assert (home / "call-count").read_text().splitlines() == ["called"]
        duplicate = subprocess.run(cmd, stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env,timeout=5)
        assert duplicate.returncode == 1 and b"already has a running bot service" in duplicate.stderr, duplicate
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT count(*) FROM jobs").fetchone() == (2,)
            assert c.execute(
                "SELECT status, conversation FROM jobs WHERE id = ?", (unsupported_job,)
            ).fetchone() == ("queued", None), "The host claimed work requiring unsupported capabilities."
        assert (home / "call-count").read_text().splitlines() == ["called"]
        print("CLI host passed: locally signed webhook, durable job, saved conversation, deduplication, exclusive runner, and unsupported queue isolation.")
    finally:
        if p.poll() is None:
            p.terminate()
            p.wait(timeout=5)
