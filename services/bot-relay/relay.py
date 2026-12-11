#!/usr/bin/env python3
"""Small outbound-polled Lynx webhook relay. Run behind a TLS reverse proxy."""
import argparse
import contextlib
import hashlib
import hmac
import json
import os
import re
import secrets
import sqlite3
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

MAX_BODY = 256 * 1024
MAX_HOOKS = 128
KEEP_EVENTS = 200
ID = r"[a-f0-9]{32}"
REPO = re.compile(r"[A-Za-z0-9-]{1,39}/[A-Za-z0-9_.-]{1,100}")


def digest(value):
    return hashlib.sha256(value.encode()).hexdigest()


def require(condition, status):
    if not condition:
        raise RequestError(status)


class RequestError(Exception):
    def __init__(self, status):
        self.status = status


def json_object(body):
    try:
        obj = json.loads(body)
    except (ValueError, RecursionError):
        raise RequestError(400) from None
    require(isinstance(obj, dict), 400)
    return obj


class Relay:
    def __init__(self, db, admin):
        self.file = db
        self.admin = digest(admin)
        fd = os.open(db, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600) if not os.path.exists(db) else None
        if fd is not None:
            os.close(fd)
        with contextlib.closing(self.db()) as con:
            con.executescript("""
                CREATE TABLE IF NOT EXISTS hooks (
                    id TEXT PRIMARY KEY, kind TEXT NOT NULL, repo TEXT NOT NULL,
                    credential TEXT NOT NULL, secret TEXT NOT NULL,
                    enabled INTEGER NOT NULL DEFAULT 0, tested INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE IF NOT EXISTS deliveries (
                    id INTEGER PRIMARY KEY AUTOINCREMENT, hook TEXT NOT NULL REFERENCES hooks
                        ON DELETE CASCADE, fingerprint TEXT NOT NULL, at INTEGER NOT NULL,
                    kind TEXT NOT NULL, run_id INTEGER,
                    UNIQUE(hook, fingerprint)
                );
            """)

    def db(self):
        con = sqlite3.connect(self.file, timeout=2)
        con.row_factory = sqlite3.Row
        con.execute("PRAGMA foreign_keys = ON")
        return con

    def create(self, con, auth, body):
        require(hmac.compare_digest(digest(auth), self.admin), 401)
        req = json_object(body)
        kind, repo = req.get("kind"), req.get("repo", "")
        require(kind in ("generic", "github") and isinstance(repo, str), 400)
        require(kind == "generic" and not repo or kind == "github" and REPO.fullmatch(repo), 400)
        require(con.execute("SELECT COUNT(*) FROM hooks").fetchone()[0] < MAX_HOOKS, 409)
        key, control, secret = secrets.token_hex(16), secrets.token_hex(32), secrets.token_hex(32)
        con.execute("INSERT INTO hooks(id,kind,repo,credential,secret) VALUES(?,?,?,?,?)",
                    (key, kind, repo.lower(), digest(control), secret))
        return 201, {"id": key, "controlToken": control, "signingSecret": secret}

    def inspect(self, con, hook, after=0):
        result = con.execute("""
            SELECT id, at, kind, run_id FROM deliveries WHERE hook = ? AND id > ?
            ORDER BY id DESC LIMIT ?
        """, (hook["id"], after, KEEP_EVENTS))
        return 200, {
            "enabled": bool(hook["enabled"]),
            "tested": bool(hook["tested"]),
            "deliveries": [{"id": row["id"], "at": row["at"], "kind": row["kind"], "runId": row["run_id"]} for row in result],
        }

    def insert(self, con, hook, fingerprint, kind, run_id):
        cursor = con.execute(
            "INSERT OR IGNORE INTO deliveries(hook,fingerprint,at,kind,run_id) VALUES(?,?,?,?,?)",
            (hook["id"], fingerprint, int(time.time()), kind, run_id))
        if cursor.rowcount == 0:
            return 200, {"status": "duplicate"}
        con.execute("""
            DELETE FROM deliveries WHERE hook = ? AND id NOT IN (
                SELECT id FROM deliveries WHERE hook = ? ORDER BY id DESC LIMIT ?
            )
        """, (hook["id"], hook["id"], KEEP_EVENTS))
        return 202, {"status": kind}

    def accept(self, con, hook, headers, body, *, synthetic=False):
        signed = "sha256=" + hmac.new(hook["secret"].encode(), body, hashlib.sha256).hexdigest()
        signature = headers.get("X-Hub-Signature-256", "")
        require(isinstance(signature, str) and signature.isascii() and len(signature) == 71, 401)
        require(hmac.compare_digest(signed, signature), 401)
        if not hook["enabled"] and not synthetic:
            return 200, {"status": "paused"}
        obj = json_object(body)
        run_id = None
        if hook["kind"] == "github":
            repository, run = obj.get("repository"), obj.get("workflow_run")
            if not (headers.get("X-GitHub-Event") == "workflow_run"
                    and obj.get("action") == "completed"
                    and isinstance(repository, dict)
                    and isinstance(repository.get("full_name"), str)
                    and repository["full_name"].lower() == hook["repo"]
                    and isinstance(run, dict) and run.get("conclusion") == "failure"):
                return 200, {"status": "ignored"}
            run_id = run.get("id")
            require(type(run_id) is int and 0 < run_id < 2**53, 400)
        # Store no event body, user text, sender-supplied URL or headers. Dedup uses the signed body
        # (not a mutable request header) and a bot-specific bounded history.
        fingerprint = hashlib.sha256(body).hexdigest()
        return self.insert(con, hook, fingerprint, "test" if synthetic else "received", run_id)

    def dispatch(self, method, url, headers, body=b""):
        # Bearer tokens generated here are ASCII; reject non-ASCII before compare_digest.
        auth = headers.get("Authorization", "").removeprefix("Bearer ")
        with contextlib.closing(self.db()) as con, con:
            if method == "POST":
                con.execute("BEGIN IMMEDIATE")
            if method == "POST" and url == "/v1/hooks":
                return self.create(con, auth, body)
            match = re.fullmatch(rf"/hooks/({ID})", url)
            if match and method == "POST":
                hook = con.execute("SELECT * FROM hooks WHERE id = ?", (match[1],)).fetchone()
                require(hook is not None, 404)
                return self.accept(con, hook, headers, body)
            match = re.fullmatch(rf"/v1/hooks/({ID})(?:/(test|state|remove|rotate))?(?:\?after=([0-9]{{1,15}}))?", url)
            require(match is not None, 404)
            hook = con.execute("SELECT * FROM hooks WHERE id = ?", (match[1],)).fetchone()
            require(hook is not None, 404)
            require(hmac.compare_digest(digest(auth), hook["credential"]), 401)
            if method == "GET" and not match[2]:
                return self.inspect(con, hook, int(match[3] or 0))
            if method == "POST" and match[2] == "test":
                # Make a genuine signed receipt locally, through the same parser used by GitHub.
                test_body = json.dumps({
                    "action": "completed",
                    "repository": {"full_name": hook["repo"]},
                    "workflow_run": {"id": 1, "conclusion": "failure"},
                    "nonce": secrets.token_hex(16),
                }).encode()
                sig = hmac.new(hook["secret"].encode(), test_body, hashlib.sha256).hexdigest()
                reply = self.accept(con, hook, {"X-Hub-Signature-256": "sha256=" + sig,
                                               "X-GitHub-Event": "workflow_run"}, test_body, synthetic=True)
                con.execute("UPDATE hooks SET tested = 1 WHERE id = ?", (hook["id"],))
                return reply
            if method == "POST" and match[2] == "state":
                enabled = json_object(body).get("enabled")
                require(type(enabled) is bool, 400)
                require(not enabled or hook["tested"], 409)
                con.execute("UPDATE hooks SET enabled = ? WHERE id = ?", (enabled, hook["id"]))
                return 200, {"enabled": enabled}
            if method == "POST" and match[2] == "rotate":
                secret = secrets.token_hex(32)
                con.execute("UPDATE hooks SET secret = ?, tested = 0, enabled = 0 WHERE id = ?",
                            (secret, hook["id"]))
                return 200, {"signingSecret": secret}
            if method == "POST" and match[2] == "remove":
                con.execute("DELETE FROM hooks WHERE id = ?", (hook["id"],))
                return 200, {"removed": True}
            raise RequestError(404)


class Handler(BaseHTTPRequestHandler):
    def setup(self):
        super().setup()
        self.connection.settimeout(5)

    def log_message(self, *_):
        pass  # Do not record credential-bearing headers, routes or payloads.

    def serve(self):
        try:
            body = b""
            if self.command == "POST":
                require(not self.headers.get("Transfer-Encoding"), 400)
                try:
                    length = int(self.headers.get("Content-Length", "0"))
                except ValueError:
                    raise RequestError(400) from None
                require(0 <= length <= MAX_BODY, 413)
                body = self.rfile.read(length)
                require(len(body) == length, 400)
            status, obj = self.server.relay.dispatch(self.command, self.path, self.headers, body)
        except RequestError as error:
            status, obj = error.status, {"error": error.status}
        except (OSError, sqlite3.Error, UnicodeError, ValueError, RecursionError):
            status, obj = 500, {"error": 500}
        reply = json.dumps(obj, separators=(",", ":")).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(reply)))
        self.end_headers()
        self.wfile.write(reply)

    do_GET = do_POST = serve


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--listen", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8921)
    parser.add_argument("--database", default="lynx-bot-relay.sqlite")
    args = parser.parse_args()
    token = os.environ.get("LYNX_RELAY_ADMIN_TOKEN", "")
    if not re.fullmatch(r"[a-fA-F0-9]{64}", token):
        parser.error("LYNX_RELAY_ADMIN_TOKEN must be a random, 32-byte value encoded as 64 hex characters")
    os.umask(0o077)
    with HTTPServer((args.listen, args.port), Handler) as server:
        server.relay = Relay(args.database, token)
        print(f"Lynx bot relay listening on {server.server_port}", flush=True)
        server.serve_forever()


if __name__ == "__main__":
    main()
