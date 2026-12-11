#!/usr/bin/env python3
"""Small outbound-polled Lynx webhook relay. Run behind a TLS reverse proxy."""
import argparse
import contextlib
import hashlib
import hmac
import io
import json
import os
import re
import secrets
import sqlite3
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from webhook_projection import project, valid_configuration

MAX_BODY = 256 * 1024
TIMESTAMP_WINDOW = 300  # Seconds of clock skew allowed on X-Lynx-Timestamp.
LEGACY_SIGNATURE = 1
TIMESTAMPED_SIGNATURE = 2
REQUEST_TIMEOUT = 10.0  # Absolute budget for reading one complete request.
RESPONSE_TIMEOUT = 2.0
MAX_REQUESTS = 16
MAX_HOOKS = 128
MAX_PROJECTIONS_PER_HOOK = 24
KEEP_EVENTS = 200
KEEP_EVENT_FINGERPRINTS = 1000
# Stay below the desktop's 128 KiB cap even for pages of large Unicode labels.
MAX_EVENT_PAGE_BYTES = 96 * 1024
MAX_EVENT_ID = 2**53 - 1  # Exactly representable by JavaScript clients.
ID = r"[a-f0-9]{32}"
REPO = re.compile(r"[A-Za-z0-9-]{1,39}/[A-Za-z0-9_.-]{1,100}")
SHA = re.compile(r"(?:[0-9a-fA-F]{40}|[0-9a-fA-F]{64})")
TIMESTAMP = re.compile(r"[0-9]{1,12}")
EVENT_ID = re.compile(r"[A-Za-z0-9._:-]{1,128}")
GITHUB_HOOKS = ("github", "github_events")
PR_ACTIONS = ("opened", "reopened", "synchronize", "ready_for_review")


def digest(value):
    return hashlib.sha256(value.encode()).hexdigest()


def require(condition, status):
    if not condition:
        raise RequestError(status)


class RequestError(Exception):
    def __init__(self, status):
        self.status = status


def invalid_json_constant(_name):
    raise ValueError("not a JSON constant")


def json_object(body):
    try:
        obj = json.loads(body, parse_constant=invalid_json_constant)
    except (ValueError, RecursionError):
        raise RequestError(400) from None
    require(isinstance(obj, dict), 400)
    return obj


def json_bytes(value):
    return json.dumps(value, separators=(",", ":")).encode()


def single_header(headers, name, status):
    if hasattr(headers, "get_all"):
        values = headers.get_all(name) or []
        require(len(values) <= 1, status)
        return values[0] if values else None
    return headers.get(name)


def signed_message(version, headers, body):
    if version == LEGACY_SIGNATURE:
        return body
    require(version == TIMESTAMPED_SIGNATURE, 400)
    timestamp = single_header(headers, "X-Lynx-Timestamp", 400)
    require(isinstance(timestamp, str) and TIMESTAMP.fullmatch(timestamp), 400)
    require(abs(int(time.time()) - int(timestamp)) <= TIMESTAMP_WINDOW, 401)
    return timestamp.encode("ascii") + b"." + body


def object_or_empty(value):
    return value if isinstance(value, dict) else {}


def numeric_id(value):
    return value if type(value) is int and 0 < value <= MAX_EVENT_ID else None


def branch_name(value):
    # Git ref-like metadata is for matching only, never shell arguments or prompt content.
    if not (isinstance(value, str) and 0 < len(value) <= 200 and value.isprintable()
            and not re.search(r"[\s~^:?*\[\\]", value) and not value.startswith(("-", "/"))
            and not value.endswith((".", "/")) and value != "@" and "@{" not in value
            and ".." not in value and "//" not in value):
        return None
    if len(value.encode("utf-8")) > 200 or any(
            part.startswith(".") or part.endswith(".lock") for part in value.split("/")):
        return None
    return value


def commit_sha(value):
    return value.lower() if isinstance(value, str) and SHA.fullmatch(value) else None


def label_names(value):
    if not isinstance(value, list):
        return []
    names = {}
    for label in value[:100]:
        name = object_or_empty(label).get("name")
        if (isinstance(name, str) and 0 < len(name) <= 120 and name.isprintable()
                and name == name.strip() and len(name.encode("utf-8")) <= 120):
            names[name] = None
        if len(names) == 32:
            break
    return list(names)


def event_fact(event, *, repository=None, branch=None, pull_request=None, head_sha=None,
               draft=False, fork=False, labels=None, run_id=None):
    return {
        "event": event,
        "repositoryId": numeric_id(repository.get("id")) if repository else None,
        "repository": repository["full_name"].lower() if repository else None,
        "branch": branch_name(branch),
        "pullRequest": pull_request,
        "headSha": commit_sha(head_sha),
        "draft": draft,
        "fork": fork,
        "labels": label_names(labels),
        "runId": run_id,
    }


def external_head(repository, head):
    # Take only signed identities, never the header, author, repo fork flag, or head ref.
    # Missing/contradictory metadata must not classify unknown code as same-repo.
    current_id = numeric_id(repository.get("id"))
    head_id = numeric_id(head.get("id"))
    head_name = head.get("full_name")
    if current_id is not None and head_id is not None:
        return current_id != head_id or (
            isinstance(head_name, str) and head_name.lower() != repository["full_name"].lower())
    return not (isinstance(head_name, str) and head_name.lower() == repository["full_name"].lower())


def github_fact(repo, event, obj):
    repository = object_or_empty(obj.get("repository"))
    name, action = repository.get("full_name"), obj.get("action")
    if not isinstance(name, str) or name.lower() != repo:
        return None, None
    if event == "pull_request" and action in PR_ACTIONS:
        pr = object_or_empty(obj.get("pull_request"))
        head = object_or_empty(pr.get("head"))
        base = object_or_empty(pr.get("base"))
        number = numeric_id(obj.get("number"))
        require(numeric_id(repository.get("id")) is not None and number is not None
                and ("number" not in pr or numeric_id(pr["number"]) == number)
                and commit_sha(head.get("sha")) is not None, 400)
        return event_fact(
            f"github.pull_request.{action}", repository=repository, branch=base.get("ref"),
            pull_request=number, head_sha=head.get("sha"), draft=pr.get("draft") is not False,
            fork=external_head(repository, object_or_empty(head.get("repo"))), labels=pr.get("labels"),
        ), None
    if event == "workflow_run" and action == "completed":
        run = object_or_empty(obj.get("workflow_run"))
        if run.get("conclusion") != "failure":
            return None, None
        run_id = numeric_id(run.get("id"))
        require(run_id is not None, 400)
        prs = run.get("pull_requests")
        number = numeric_id(object_or_empty(prs[0]).get("number")) if isinstance(prs, list) and len(prs) == 1 else None
        attempt = numeric_id(run.get("run_attempt", 1))
        require(attempt is not None, 400)
        return event_fact(
            "github.workflow_run.failed", repository=repository, branch=run.get("head_branch"),
            pull_request=number, head_sha=run.get("head_sha"), run_id=run_id,
            fork=external_head(repository, object_or_empty(run.get("head_repository"))),
        ), digest(f"github.workflow_run.failed:{repo}:{run_id}:{attempt}")
    return None, None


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
                    enabled INTEGER NOT NULL DEFAULT 0, tested INTEGER NOT NULL DEFAULT 0,
                    signing_version INTEGER NOT NULL DEFAULT 1 CHECK(signing_version IN (1, 2))
                );
                CREATE TABLE IF NOT EXISTS deliveries (
                    id INTEGER PRIMARY KEY AUTOINCREMENT, hook TEXT NOT NULL REFERENCES hooks
                        ON DELETE CASCADE, fingerprint TEXT NOT NULL, at INTEGER NOT NULL,
                    kind TEXT NOT NULL, run_id INTEGER,
                    UNIQUE(hook, fingerprint)
                );
                CREATE TABLE IF NOT EXISTS trigger_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT, hook TEXT NOT NULL REFERENCES hooks
                        ON DELETE CASCADE, at INTEGER NOT NULL, fact TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS trigger_events_by_hook ON trigger_events(hook,id);
                CREATE TABLE IF NOT EXISTS trigger_event_fingerprints (
                    event_id INTEGER PRIMARY KEY, hook TEXT NOT NULL REFERENCES hooks
                        ON DELETE CASCADE, fingerprint TEXT NOT NULL, UNIQUE(hook,fingerprint)
                );
                CREATE INDEX IF NOT EXISTS trigger_event_fingerprints_by_hook
                    ON trigger_event_fingerprints(hook,event_id);
                CREATE TABLE IF NOT EXISTS trigger_replay (
                    hook TEXT PRIMARY KEY REFERENCES hooks ON DELETE CASCADE,
                    floor INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS webhook_projections (
                    hook TEXT NOT NULL REFERENCES hooks ON DELETE CASCADE,
                    rule TEXT NOT NULL, revision TEXT NOT NULL, configuration TEXT NOT NULL,
                    PRIMARY KEY(hook, rule), UNIQUE(hook, rule, revision)
                );
                CREATE TABLE IF NOT EXISTS webhook_contexts (
                    hook TEXT NOT NULL, rule TEXT NOT NULL, revision TEXT NOT NULL,
                    event_id INTEGER NOT NULL REFERENCES trigger_events ON DELETE CASCADE,
                    context TEXT NOT NULL, PRIMARY KEY(hook, rule, revision, event_id),
                    FOREIGN KEY(hook, rule, revision) REFERENCES webhook_projections(hook,rule,revision) ON DELETE CASCADE
                );
                CREATE INDEX IF NOT EXISTS webhook_contexts_by_event ON webhook_contexts(event_id);
            """)
            # Do not invalidate working senders on upgrade. Only creating or
            # explicitly rotating a generic hook opts into the new protocol.
            with con:
                con.execute("BEGIN IMMEDIATE")
                columns = {row["name"] for row in con.execute("PRAGMA table_info(hooks)")}
                if "signing_version" not in columns:
                    con.execute(
                        "ALTER TABLE hooks ADD COLUMN signing_version INTEGER NOT NULL DEFAULT 1 "
                        "CHECK(signing_version IN (1, 2))")

    def db(self):
        con = sqlite3.connect(self.file, timeout=2)
        con.row_factory = sqlite3.Row
        con.execute("PRAGMA foreign_keys = ON")
        con.execute("PRAGMA secure_delete = ON")
        return con

    def create(self, con, auth, body):
        require(hmac.compare_digest(digest(auth), self.admin), 401)
        req = json_object(body)
        kind, repo = req.get("kind"), req.get("repo", "")
        require(kind in ("generic", *GITHUB_HOOKS) and isinstance(repo, str), 400)
        require(kind == "generic" and not repo or kind in GITHUB_HOOKS and REPO.fullmatch(repo), 400)
        require(con.execute("SELECT COUNT(*) FROM hooks").fetchone()[0] < MAX_HOOKS, 409)
        key, control, secret = secrets.token_hex(16), secrets.token_hex(32), secrets.token_hex(32)
        version = TIMESTAMPED_SIGNATURE if kind == "generic" else LEGACY_SIGNATURE
        con.execute("INSERT INTO hooks(id,kind,repo,credential,secret,signing_version) VALUES(?,?,?,?,?,?)",
                    (key, kind, repo.lower(), digest(control), secret, version))
        return 201, {"id": key, "controlToken": control, "signingSecret": secret,
                     "signingVersion": version}

    def inspect(self, con, hook, after=0):
        result = con.execute("""
            SELECT id, at, kind, run_id FROM deliveries WHERE hook = ? AND id > ?
            ORDER BY id DESC LIMIT ?
        """, (hook["id"], after, KEEP_EVENTS))
        return 200, {
            "enabled": bool(hook["enabled"]),
            "tested": bool(hook["tested"]),
            "signingVersion": hook["signing_version"],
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

    def configure_projection(self, con, hook, body):
        req = json_object(body)
        require(hook["kind"] == "generic" and set(req) == {"rule", "revision", "configuration"}, 400)
        rule, revision, config = req["rule"], req["revision"], req["configuration"]
        require(isinstance(rule, str) and re.fullmatch(ID, rule)
                and isinstance(revision, str) and re.fullmatch(ID, revision), 400)
        if config is None:
            con.execute("DELETE FROM webhook_projections WHERE hook=? AND rule=? AND revision=?",
                        (hook["id"], rule, revision))
        else:
            require(hook["enabled"] and hook["tested"], 409)
            require(valid_configuration(config), 400)
            size = con.execute(
                "SELECT count(*) FROM webhook_projections WHERE hook=? AND rule<>?",
                (hook["id"], rule)).fetchone()[0]
            require(size < MAX_PROJECTIONS_PER_HOOK, 409)
            # A repeated/changed setup starts at a new retention boundary; old context is dropped.
            con.execute("DELETE FROM webhook_projections WHERE hook=? AND rule=?", (hook["id"], rule))
            con.execute("INSERT INTO webhook_projections VALUES(?,?,?,?)",
                        (hook["id"], rule, revision, json_bytes(config).decode()))
        return 200, {"latestId": self.event_bounds(con, hook)[1]}

    def event_bounds(self, con, hook):
        stored_floor = con.execute("SELECT floor FROM trigger_replay WHERE hook = ?", (hook["id"],)).fetchone()
        floor = stored_floor["floor"] if stored_floor is not None else 0
        latest = con.execute("SELECT id FROM trigger_events WHERE hook = ? ORDER BY id DESC LIMIT 1",
                             (hook["id"],)).fetchone()
        return floor, latest["id"] if latest is not None else floor

    def events(self, con, hook, after, projection=None):
        floor, latest = self.event_bounds(con, hook)
        page = {"events": [], "replayFloor": floor, "latestId": latest}
        remaining = MAX_EVENT_PAGE_BYTES - len(json_bytes(page))
        if projection is None:
            result = con.execute("""
                SELECT id, at, fact, NULL AS context FROM trigger_events WHERE hook = ? AND id > ?
                ORDER BY id LIMIT ?
            """, (hook["id"], after, KEEP_EVENTS))
        else:
            require(hook["kind"] == "generic" and con.execute("""
                SELECT 1 FROM webhook_projections WHERE hook=? AND rule=? AND revision=?
            """, (hook["id"], *projection)).fetchone(), 404)
            # Include metadata for nonmatches so the client can move its replay cursor.
            result = con.execute("""
                SELECT e.id, e.at, e.fact, p.context FROM trigger_events e
                LEFT JOIN webhook_contexts p ON p.event_id=e.id AND p.hook=e.hook
                    AND p.rule=? AND p.revision=?
                WHERE e.hook=? AND e.id>? ORDER BY e.id LIMIT ?
            """, (*projection, hook["id"], after, KEEP_EVENTS))
        for row in result:
            event = {"id": row["id"], "at": row["at"], **json.loads(row["fact"])}
            if row["context"] is not None:
                event["webhookContext"] = json.loads(row["context"])
            size = len(json_bytes(event)) + 1  # Includes the potential array comma.
            if size > remaining:
                break
            page["events"].append(event)
            remaining -= size
        return 200, page

    def insert_event(self, con, hook, fingerprint, fact, payload=None):
        if con.execute("""
            SELECT 1 FROM trigger_event_fingerprints WHERE hook = ? AND fingerprint = ?
        """, (hook["id"], fingerprint)).fetchone():
            return False
        cursor = con.execute("INSERT INTO trigger_events(hook,at,fact) VALUES(?,?,?)",
                             (hook["id"], int(time.time()), json_bytes(fact).decode()))
        con.execute("INSERT INTO trigger_event_fingerprints(event_id,hook,fingerprint) VALUES(?,?,?)",
                    (cursor.lastrowid, hook["id"], fingerprint))
        if payload is not None:
            rows = con.execute("SELECT rule,revision,configuration FROM webhook_projections WHERE hook=?",
                               (hook["id"],))
            for row in rows:
                context = project(payload, json.loads(row["configuration"]))
                if context is not None:
                    con.execute("INSERT INTO webhook_contexts VALUES(?,?,?,?,?)",
                                (hook["id"], row["rule"], row["revision"], cursor.lastrowid,
                                 json_bytes(context).decode()))
        trim = con.execute("""
            SELECT id FROM trigger_events WHERE hook = ? ORDER BY id DESC LIMIT 1 OFFSET ?
        """, (hook["id"], KEEP_EVENTS)).fetchone()
        if trim is not None:
            con.execute("""
                INSERT INTO trigger_replay(hook,floor) VALUES(?,?)
                ON CONFLICT(hook) DO UPDATE SET floor = MAX(floor, excluded.floor)
            """, (hook["id"], trim["id"]))
            con.execute("DELETE FROM trigger_events WHERE hook = ? AND id <= ?", (hook["id"], trim["id"]))
        con.execute("""
            DELETE FROM trigger_event_fingerprints WHERE hook = ? AND event_id <= (
                SELECT event_id FROM trigger_event_fingerprints WHERE hook = ?
                ORDER BY event_id DESC LIMIT 1 OFFSET ?
            )
        """, (hook["id"], hook["id"], KEEP_EVENT_FINGERPRINTS))
        return True

    def accept(self, con, hook, headers, body, *, synthetic=False):
        version = hook["signing_version"]
        signed_body = signed_message(version, headers, body)
        signed = "sha256=" + hmac.new(hook["secret"].encode(), signed_body, hashlib.sha256).hexdigest()
        signature = single_header(headers, "X-Hub-Signature-256", 401)
        require(isinstance(signature, str) and signature.isascii() and len(signature) == 71, 401)
        require(hmac.compare_digest(signed, signature), 401)
        if not hook["enabled"] and not synthetic:
            return 200, {"status": "paused"}
        obj = json_object(body)
        run_id = None
        fact = fact_fingerprint = None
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
        elif hook["kind"] == "github_events":
            fact, fact_fingerprint = github_fact(hook["repo"], headers.get("X-GitHub-Event"), obj)
            if fact is None:
                return 200, {"status": "ignored"}
            run_id = fact["runId"]
        elif hook["kind"] == "generic":
            fact = event_fact("webhook.received")
        # Store only a hash, not identifying information supplied by the sender.
        # In v2, an explicitly signed stable ID takes precedence over changing
        # signature bytes; in v1 no reserved payload fields are introduced.
        fingerprint = hashlib.sha256(signed_body).hexdigest()
        if hook["kind"] == "generic" and version == TIMESTAMPED_SIGNATURE and "event_id" in obj:
            event_id = obj["event_id"]
            require(isinstance(event_id, str) and EVENT_ID.fullmatch(event_id), 400)
            fingerprint = digest(f"event_id:{event_id}")
        if fact is not None and not synthetic:
            # Generic histories can predate the typed feed. A retry of one of those receipts
            # must not create a live trigger retroactively.
            if con.execute("SELECT 1 FROM deliveries WHERE hook = ? AND fingerprint = ?",
                           (hook["id"], fingerprint)).fetchone():
                return 200, {"status": "duplicate"}
            if hook["kind"] == "generic" and version == TIMESTAMPED_SIGNATURE:
                legacy = hashlib.sha256(body).hexdigest()
                # Existing receipts (including legacy feeds) are not replayed
                # just because the sender moved to the timestamped scheme.
                if (con.execute("SELECT 1 FROM deliveries WHERE hook = ? AND fingerprint = ?",
                                (hook["id"], legacy)).fetchone()
                    or con.execute("SELECT 1 FROM trigger_event_fingerprints WHERE hook = ? AND fingerprint = ?",
                                   (hook["id"], digest(f"body:{legacy}"))).fetchone()):
                    return 200, {"status": "duplicate"}
            if not self.insert_event(con, hook, fact_fingerprint or digest(f"body:{fingerprint}"), fact,
                                     obj if hook["kind"] == "generic" else None):
                return 200, {"status": "duplicate"}
        return self.insert(con, hook, fingerprint, "test" if synthetic else "received", run_id)

    def dispatch(self, method, url, headers, body=b""):
        auth_header = headers.get("Authorization", "")
        auth = auth_header.removeprefix("Bearer ")
        with contextlib.closing(self.db()) as con, con:
            con.execute("BEGIN IMMEDIATE" if method == "POST" else "BEGIN")
            if method == "POST" and url == "/v1/hooks":
                return self.create(con, auth, body)
            match = re.fullmatch(rf"/hooks/({ID})", url)
            if match and method == "POST":
                hook = con.execute("SELECT * FROM hooks WHERE id = ?", (match[1],)).fetchone()
                require(hook is not None, 404)
                return self.accept(con, hook, headers, body)
            match = re.fullmatch(
                rf"/v1/hooks/({ID})(?:/(test|state|remove|rotate|events|projection))?"
                rf"(?:/({ID})/({ID}))?(?:\?after=([0-9]{{1,16}}))?", url)
            require(match is not None, 404)
            hook = con.execute("SELECT * FROM hooks WHERE id = ?", (match[1],)).fetchone()
            require(hook is not None, 404)
            require(hmac.compare_digest(digest(auth), hook["credential"]), 401)
            require(match[3] is None or method == "GET" and match[2] == "events", 404)
            if method == "GET" and match[2] in (None, "events"):
                after = int(match[5] or 0)
                require(after <= MAX_EVENT_ID, 400)
                if match[2] == "events":
                    require(auth_header.startswith("Bearer "), 401)
                    return self.events(con, hook, after, (match[3], match[4]) if match[3] else None)
                return self.inspect(con, hook, after)
            if method == "POST" and match[2] == "projection":
                require(auth_header.startswith("Bearer ") and match[5] is None, 401)
                return self.configure_projection(con, hook, body)
            if method == "POST" and match[2] == "test":
                # Make a genuine signed receipt locally, through the same parser used by GitHub.
                test_body = json.dumps({
                    "action": "completed",
                    "repository": {"full_name": hook["repo"]},
                    "workflow_run": {"id": 1, "conclusion": "failure"},
                    "nonce": secrets.token_hex(16),
                }).encode()
                headers = {"X-GitHub-Event": "workflow_run"}
                version = hook["signing_version"]
                if version == TIMESTAMPED_SIGNATURE:
                    headers["X-Lynx-Timestamp"] = str(int(time.time()))
                signed_body = signed_message(version, headers, test_body)
                sig = hmac.new(hook["secret"].encode(), signed_body, hashlib.sha256).hexdigest()
                headers["X-Hub-Signature-256"] = "sha256=" + sig
                reply = self.accept(con, hook, headers, test_body, synthetic=True)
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
                version = TIMESTAMPED_SIGNATURE if hook["kind"] == "generic" else LEGACY_SIGNATURE
                con.execute("UPDATE hooks SET secret=?, tested=0, enabled=0, signing_version=? WHERE id=?",
                            (secret, version, hook["id"]))
                return 200, {"signingSecret": secret, "signingVersion": version}
            if method == "POST" and match[2] == "remove":
                con.execute("DELETE FROM hooks WHERE id = ?", (hook["id"],))
                return 200, {"removed": True}
            raise RequestError(404)


class DeadlineReader(io.RawIOBase):
    """Apply the same deadline to every actual socket read, including buffered HTTP parsing."""

    def __init__(self, connection, deadline):
        super().__init__()
        self.connection = connection
        self.deadline = deadline

    def readable(self):
        return True

    def readinto(self, buffer):
        left = self.deadline - time.monotonic()
        if left <= 0:
            raise TimeoutError("request read deadline expired")
        self.connection.settimeout(left)
        return self.connection.recv_into(buffer)


class Handler(BaseHTTPRequestHandler):
    def setup(self):
        self.deadline = time.monotonic() + REQUEST_TIMEOUT
        super().setup()
        self.rfile.close()
        self.rfile = io.BufferedReader(DeadlineReader(self.connection, self.deadline))

    def log_message(self, *_):
        pass  # Do not record credential-bearing headers, routes or payloads.

    def serve(self):
        try:
            body = b""
            if self.command == "POST":
                require(not self.headers.get_all("Transfer-Encoding"), 400)
                raw_length = single_header(self.headers, "Content-Length", 400)
                if raw_length is None:
                    length = 0
                else:
                    # int() alone would accept "1_0" and "+5".
                    require(raw_length.isascii() and raw_length.isdigit(), 400)
                    digits = raw_length.lstrip("0") or "0"
                    require(len(digits) <= len(str(MAX_BODY)), 413)
                    length = int(digits)
                    require(length <= MAX_BODY, 413)
                body = self.rfile.read(length)
                require(len(body) == length, 400)
            require(time.monotonic() <= self.deadline, 408)
            status, obj = self.server.relay.dispatch(self.command, self.path, self.headers, body)
        except RequestError as error:
            status, obj = error.status, {"error": error.status}
        except TimeoutError:
            status, obj = 408, {"error": 408}
        except (OSError, sqlite3.Error, UnicodeError, ValueError, RecursionError):
            status, obj = 500, {"error": 500}
        reply = json_bytes(obj)
        # A peer that has gone away does not get a second exception or traceback.
        with contextlib.suppress(OSError):
            self.connection.settimeout(RESPONSE_TIMEOUT)
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Content-Length", str(len(reply)))
            self.end_headers()
            self.wfile.write(reply)

    do_GET = do_POST = serve


class RelayServer(ThreadingHTTPServer):
    request_queue_size = 32

    def __init__(self, *args, max_requests=MAX_REQUESTS, **kwargs):
        self.request_slots = threading.BoundedSemaphore(max_requests)
        super().__init__(*args, **kwargs)

    def process_request(self, request, client_address):
        if not self.request_slots.acquire(blocking=False):
            reply = b'{"error":503}'
            with contextlib.suppress(OSError):
                # Never tie up the accepting thread for a regular response timeout.
                request.settimeout(0.05)
                request.sendall(
                    b"HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\n"
                    b"Retry-After: 3\r\nCache-Control: no-store\r\n"
                    b"Content-Type: application/json\r\nContent-Length: "
                    + str(len(reply)).encode("ascii") + b"\r\n\r\n" + reply)
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, client_address)
        except BaseException:
            self.request_slots.release()
            raise

    def process_request_thread(self, request, client_address):
        try:
            super().process_request_thread(request, client_address)
        finally:
            self.request_slots.release()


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
    with RelayServer((args.listen, args.port), Handler) as server:
        server.relay = Relay(args.database, token)
        print(f"Lynx bot relay listening on {server.server_port}", flush=True)
        server.serve_forever()


if __name__ == "__main__":
    main()
