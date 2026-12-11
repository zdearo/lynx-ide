import hashlib
import hmac
import io
import json
import sqlite3
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request
from pathlib import Path
from unittest.mock import patch

from relay import DeadlineReader, Handler, Relay, RelayServer


class LoopbackRelayTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.db = str(Path(self.tmp.name) / "relay.sqlite")
        self.server = RelayServer(("127.0.0.1", 0), Handler)
        self.server.relay = Relay(self.db, "a" * 64)
        self.addCleanup(self.server.server_close)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.addCleanup(self.server.shutdown)
        self.origin = f"http://127.0.0.1:{self.server.server_port}"

    def request(self, path, value=None, token=None, headers=None, raw=None):
        req = urllib.request.Request(
            self.origin + path,
            data=raw if raw is not None else None if value is None else json.dumps(value).encode(),
            headers={
                **({} if token is None else {"Authorization": f"Bearer {token}"}),
                **(headers or {}),
            },
        )
        try:
            reply = urllib.request.urlopen(req, timeout=3)
        except urllib.error.HTTPError as error:
            reply = error
        with reply:
            return reply.status, json.load(reply)

    def hook(self, repo="My-Org/MyApp", kind="github"):
        status, hook = self.request("/v1/hooks", {"kind": kind, "repo": repo}, "a" * 64)
        self.assertEqual(status, 201)
        hook["kind"] = kind
        return hook

    def control(self, hook, action="", body=None):
        return self.request("/v1/hooks/" + hook["id"] + action, body, hook["controlToken"])

    def enable(self, hook):
        self.assertEqual(self.control(hook, "/test", {})[0], 202)
        self.assertEqual(self.control(hook, "/state", {"enabled": True})[0], 200)

    def event_feed(self, hook, after=0):
        status, feed = self.control(hook, f"/events?after={after}")
        self.assertEqual(status, 200)
        return feed

    def delivery(self, hook, value, *, event=None, delivery=None, secret=None, timestamp=None):
        raw = json.dumps(value).encode()
        headers = {}
        signed_body = raw
        if hook.get("signingVersion") == 2:
            stamp = str(int(time.time()) if timestamp is None else timestamp)
            headers["X-Lynx-Timestamp"] = stamp
            signed_body = stamp.encode() + b"." + raw
        signature = hmac.new((secret or hook["signingSecret"]).encode(), signed_body, hashlib.sha256).hexdigest()
        return self.request("/hooks/" + hook["id"], raw=raw, headers={
            "X-Hub-Signature-256": "sha256=" + signature,
            **headers,
            **({"X-GitHub-Event": event} if event else {}),
            **({"X-GitHub-Delivery": delivery} if delivery else {}),
        })

    def pull_request(self, action="opened", *, draft=False, repo="My-Org/MyApp", fork=False):
        return {
            "action": action,
            "repository": {"full_name": repo, "id": 42},
            "number": 5,
            "pull_request": {
                "number": 5, "draft": draft,
                "head": {"ref": "feat/été", "sha": "A" * 40,
                         "repo": {"full_name": "elsewhere/myapp" if fork else repo, "id": 43 if fork else 42}},
                "base": {"ref": "release/été"},
                "labels": [{"name": "review"}, {"name": "urgente agora"}, {"name": "review"},
                           {"name": "hidden\x00escape"}, {"name": "é" * 61}, {"name": "  "}],
                "title": "NEVER_PERSIST_TITLE", "body": "NEVER_PERSIST_DESCRIPTION",
                "url": "https://never-persist.test",
            },
            "sender": {"login": "NEVER_PERSIST_SENDER"},
        }

    def send(self, hook, *, repo="my-org/myapp", conclusion="failure", run=1234,
             event="workflow_run", secret=None, command="EXTERNAL TEXT MUST NOT BE STORED"):
        value = {
            "action": "completed",
            "repository": {"full_name": repo},
            "workflow_run": {"id": run, "conclusion": conclusion, "irrelevant": command},
        }
        raw = json.dumps(value).encode()
        signed = hmac.new((secret or hook["signingSecret"]).encode(), raw, hashlib.sha256).hexdigest()
        return self.request("/hooks/" + hook["id"], raw=raw, headers={
            "X-GitHub-Event": event, "X-Hub-Signature-256": "sha256=" + signed,
        })

    def test_github_receipt_lifecycle_and_scope(self):
        hook = self.hook()
        ctl, key = "/v1/hooks/" + hook["id"], hook["controlToken"]
        self.assertEqual(self.request(ctl + "/state", {"enabled": True}, key)[0], 409)
        self.assertEqual(self.send(hook)[1]["status"], "paused")
        self.assertEqual(self.request(ctl + "/test", {}, key)[0], 202)
        self.assertEqual(self.request(ctl + "/state", {"enabled": True}, key)[1], {"enabled": True})
        self.assertEqual(self.send(hook, secret="c" * 64)[0], 401)
        self.assertEqual(self.send(hook, repo="different/repo")[1]["status"], "ignored")
        self.assertEqual(self.send(hook, event="issue_comment")[1]["status"], "ignored")
        self.assertEqual(self.send(hook, conclusion="success")[1]["status"], "ignored")
        self.assertEqual(self.send(hook, run=-1)[0], 400)
        self.assertEqual(self.send(hook)[0], 202)
        self.assertEqual(self.send(hook)[1]["status"], "duplicate")

        self.server.relay = Relay(self.db, "a" * 64)
        observed = self.request(ctl, token=key)[1]
        self.assertTrue(observed["enabled"])
        self.assertTrue(observed["tested"])
        self.assertEqual([row["kind"] for row in observed["deliveries"]], ["received", "test"])
        self.assertEqual(observed["deliveries"][0]["runId"], 1234)
        self.assertEqual(self.event_feed(hook), {"events": [], "replayFloor": 0, "latestId": 0})
        persisted = Path(self.db).read_bytes()
        self.assertNotIn(b"EXTERNAL TEXT MUST NOT BE STORED", persisted)
        self.assertNotIn(key.encode(), persisted)
        self.assertEqual(self.request(ctl, token="a" * 64)[0], 401)

        self.assertEqual(self.request(ctl + "/state", {"enabled": False}, key)[0], 200)
        self.assertEqual(self.send(hook, run=5678)[1]["status"], "paused")
        self.assertEqual(len(self.request(ctl, token=key)[1]["deliveries"]), 2)
        rotated = self.request(ctl + "/rotate", {}, key)[1]
        self.assertNotEqual(rotated["signingSecret"], hook["signingSecret"])
        self.assertEqual(self.send(hook)[0], 401)
        self.assertEqual(self.request(ctl + "/remove", {}, key)[0], 200)
        self.assertEqual(self.request(ctl, token=key)[0], 404)

    def test_limits_and_separate_connection_credentials(self):
        one, two = self.hook(), self.hook(repo="team/two")
        self.assertEqual(self.request("/v1/hooks/" + one["id"], token=two["controlToken"])[0], 401)
        self.assertEqual(self.request("/v1/hooks", {"kind": "github", "repo": "../not-repo"}, "a" * 64)[0], 400)
        self.assertEqual(self.request("/v1/hooks", {"kind": "unknown"}, "a" * 64)[0], 400)
        self.assertEqual(self.request("/v1/hooks", raw=b"x" * (256 * 1024 + 1), token="a" * 64)[0], 413)

    def test_generic_does_not_dispatch_body(self):
        status, hook = self.request("/v1/hooks", {"kind": "generic"}, "a" * 64)
        self.assertEqual(status, 201)
        ctl, key = "/v1/hooks/" + hook["id"], hook["controlToken"]
        self.assertEqual(self.request(ctl + "/test", {}, key)[0], 202)
        self.request(ctl + "/state", {"enabled": True}, key)
        raw = b'{"action":"arbitrary","command":"untrusted action"}'
        stamp = str(int(time.time()))
        signed = hmac.new(hook["signingSecret"].encode(), stamp.encode() + b"." + raw, hashlib.sha256).hexdigest()
        self.assertEqual(self.request("/hooks/" + hook["id"], raw=raw, headers={
            "X-Hub-Signature-256": "sha256=" + signed, "X-Lynx-Timestamp": stamp})[0], 202)
        status, history = self.request(ctl, token=key)
        self.assertEqual(status, 200)
        self.assertEqual(list(history["deliveries"][0]), ["id", "at", "kind", "runId"])
        self.assertNotIn(b"untrusted action", Path(self.db).read_bytes())

    def test_generic_payload_filters_isolate_rules_and_keep_only_opted_in_context(self):
        hook = self.hook(repo="", kind="generic")
        other = self.hook(repo="", kind="generic")
        github = self.hook(kind="github_events")
        self.enable(hook)
        self.enable(other)
        self.enable(github)
        base = {"deploy": {"status": "secret-filter-value", "environment": "production",
                           "service": "opted-in-service", "metrics": [None, 42],
                           "job/name": "other-selection", "token": "FORBIDDEN_RAW_TOKEN",
                           "long": "é" * 300, "object": {"secret": "FORBIDDEN_RAW_OBJECT"}},
                "instruction": "FORBIDDEN_SENDER_INSTRUCTION"}
        self.assertEqual(self.delivery(hook, {**base, "id": "before-enable"})[0], 202)
        before = self.event_feed(hook)["latestId"]
        shared_rule = {"path": "/deploy/status", "op": "equals",
                       "value": {"kind": "string", "value": "secret-filter-value"}}
        rule_a = {"rule": "1" * 32, "revision": "a" * 32, "configuration": {
            "filters": [shared_rule, {"path": "/deploy/environment", "op": "notEquals",
                         "value": {"kind": "string", "value": "development"}},
                        {"path": "/deploy/metrics/0", "op": "exists"}],
            "contextPaths": ["/deploy/service", "/deploy/metrics/1", "/deploy/metrics/0",
                             "/deploy/missing", "/deploy/long", "/deploy/object"]}}
        rule_b = {"rule": "2" * 32, "revision": "b" * 32, "configuration": {
            "filters": [shared_rule], "contextPaths": ["/deploy/job~1name"]}}

        def get_projection(rule, after=0):
            return self.control(hook, "/events/{rule}/{revision}?after={after}".format(after=after, **rule))

        self.assertEqual(self.control(github, "/projection", rule_a)[0], 400)
        path = "/v1/hooks/" + hook["id"] + "/projection"
        self.assertEqual(self.request(path, rule_a, other["controlToken"])[0], 401)
        self.assertEqual(self.request(path, rule_a, hook["signingSecret"])[0], 401)
        self.assertEqual(self.control(hook, "/projection", rule_a), (200, {"latestId": before}))
        self.assertEqual(self.control(hook, "/projection", rule_b), (200, {"latestId": before}))
        self.assertNotIn("webhookContext", get_projection(rule_a)[1]["events"][0])
        base_ts = int(time.time())
        self.assertEqual(self.delivery(hook, base, secret="b" * 64, timestamp=base_ts)[0], 401)
        self.assertEqual(self.delivery(hook, base, timestamp=base_ts)[1]["status"], "received")
        self.assertEqual(self.delivery(hook, base, timestamp=base_ts)[1]["status"], "duplicate")
        for data in [
            {"status": "success", "environment": "production", "metrics": [None]},
            {"status": "secret-filter-value", "environment": "development", "metrics": [None]},
            {"status": "secret-filter-value", "metrics": [None]},
        ]:
            self.assertEqual(self.delivery(hook, {"deploy": data})[0], 202)
        after_a = get_projection(rule_a, before)[1]["events"]
        after_b = get_projection(rule_b, before)[1]["events"]
        self.assertEqual(after_a[0]["webhookContext"],
                         {"/deploy/service": "opted-in-service", "/deploy/metrics/1": 42,
                          "/deploy/metrics/0": None})
        self.assertEqual(after_b[0]["webhookContext"], {"/deploy/job~1name": "other-selection"})
        self.assertTrue(all("webhookContext" not in event for event in after_a[1:]))
        self.assertTrue(all("webhookContext" not in event for event in self.event_feed(hook)["events"]))
        self.assertNotIn("opted-in-service", json.dumps(after_b))
        self.assertNotIn("other-selection", json.dumps(after_a))
        self.assertNotIn("secret-filter-value", json.dumps(after_a))
        persisted = Path(self.db).read_bytes()
        for excluded in [b"FORBIDDEN_RAW_TOKEN", b"FORBIDDEN_RAW_OBJECT", b"FORBIDDEN_SENDER_INSTRUCTION"]:
            self.assertNotIn(excluded, persisted)
        self.assertIn(b"opted-in-service", persisted)

        self.server.relay = Relay(self.db, "a" * 64)
        self.assertEqual(get_projection(rule_a, before)[1]["events"], after_a)
        self.assertEqual(self.control(hook, "/projection", {**rule_a, "configuration": None})[0], 200)
        self.assertEqual(get_projection(rule_a)[0], 404)
        self.assertNotIn(b"opted-in-service", Path(self.db).read_bytes())
        new_rule = {**rule_a, "revision": "c" * 32}
        cutoff = self.control(hook, "/projection", new_rule)[1]["latestId"]
        self.assertEqual(self.control(hook, "/projection", {**rule_a, "configuration": None})[0], 200)
        self.assertEqual(get_projection(new_rule, cutoff)[1]["events"], [])
        self.assertEqual(self.delivery(hook, base, timestamp=base_ts)[1]["status"], "duplicate")
        self.assertEqual(self.delivery(hook, {**base, "id": "new-revision"})[0], 202)
        self.assertEqual(len(get_projection(new_rule, cutoff)[1]["events"]), 1)
        self.assertEqual(self.control(hook, "/remove", {})[0], 200)
        self.assertEqual(get_projection(new_rule)[0], 404)
        self.assertNotIn(b"opted-in-service", Path(self.db).read_bytes())

    def test_projection_configuration_is_bounded_and_migrates_existing_hook_database(self):
        hook = self.hook(repo="", kind="generic")
        self.enable(hook)
        self.assertEqual(self.delivery(hook, {"secret": "migration-does-not-replay"})[0], 202)
        with sqlite3.connect(self.db) as old:
            old.execute("DROP TABLE webhook_contexts")
            old.execute("DROP TABLE webhook_projections")
        self.server.relay = Relay(self.db, "a" * 64)
        selection = {"rule": "1" * 32, "revision": "2" * 32}
        for invalid in [
            {"filters": [], "contextPaths": []},
            {"filters": [], "contextPaths": ["/duplicate", "/duplicate"]},
            {"filters": [], "contextPaths": ["/bad~2"]},
            {"filters": [], "contextPaths": ["/" + str(i) for i in range(13)]},
            {"filters": [{"path": "/data", "op": "equals"}], "contextPaths": []},
            {"filters": [{"path": "/data", "op": "exists", "value": {"kind": "null"}}], "contextPaths": []},
            {"filters": [{"path": "/data", "op": "equals",
                          "value": {"kind": "boolean", "value": 1}}], "contextPaths": []},
        ]:
            self.assertEqual(self.control(hook, "/projection", {**selection, "configuration": invalid})[0], 400)
        options = {"filters": [{"path": "/secret", "op": "exists"}], "contextPaths": []}
        cutoff = self.control(hook, "/projection", {**selection, "configuration": options})[1]["latestId"]
        self.assertGreater(cutoff, 0)
        endpoint = "/events/{rule}/{revision}?after=0".format(**selection)
        self.assertNotIn("webhookContext", self.control(hook, endpoint)[1]["events"][0])
        self.assertEqual(self.delivery(hook, {"secret": "new-unselected-do-not-store"})[0], 202)
        self.assertEqual(self.control(hook, endpoint)[1]["events"][-1]["webhookContext"], {})
        self.assertNotIn(b"new-unselected-do-not-store", Path(self.db).read_bytes())

    def test_pull_request_matching_projection_and_auth(self):
        hook = self.hook(kind="github_events")
        other = self.hook(repo="different/repo", kind="github_events")
        endpoint = "/v1/hooks/" + hook["id"] + "/events"
        payload = self.pull_request(draft=True)
        self.assertEqual(self.delivery(hook, payload, event="pull_request")[1]["status"], "paused")
        self.enable(hook)
        self.enable(other)
        self.assertEqual(self.event_feed(hook), {"events": [], "replayFloor": 0, "latestId": 0})
        for bad_token in [None, other["controlToken"], "a" * 64, hook["signingSecret"]]:
            self.assertEqual(self.request(endpoint, token=bad_token)[0], 401)
        self.assertEqual(self.request(endpoint, headers={"Authorization": hook["controlToken"]})[0], 401)
        self.assertEqual(self.request(endpoint + "?after=9007199254740992", token=hook["controlToken"])[0], 400)
        self.assertEqual(self.request(endpoint + "?after=-1", token=hook["controlToken"])[0], 404)
        self.assertEqual(self.delivery(hook, payload, event="pull_request", secret="c" * 64)[0], 401)
        self.assertEqual(self.delivery(other, payload, event="pull_request")[1]["status"], "ignored")
        self.assertEqual(self.delivery(hook, payload, event="issues")[1]["status"], "ignored")
        self.assertEqual(self.delivery(hook, self.pull_request("closed"), event="pull_request")[1]["status"], "ignored")
        self.assertEqual(self.delivery(hook, payload, event="pull_request", delivery="first")[0], 202)
        self.assertEqual(self.delivery(hook, payload, event="pull_request", delivery="changed")[1]["status"], "duplicate")
        for action in ("reopened", "synchronize", "ready_for_review"):
            self.assertEqual(self.delivery(hook, self.pull_request(action, fork=True), event="pull_request")[0], 202)

        actual = self.event_feed(hook)["events"]
        self.assertEqual([row["event"] for row in actual], [
            "github.pull_request.opened", "github.pull_request.reopened", "github.pull_request.synchronize",
            "github.pull_request.ready_for_review",
        ])
        self.assertEqual(actual[0], {
            "id": actual[0]["id"], "at": actual[0]["at"], "event": "github.pull_request.opened",
            "repositoryId": 42, "repository": "my-org/myapp", "branch": "release/été", "pullRequest": 5,
            "headSha": "a" * 40, "draft": True, "fork": False, "labels": ["review", "urgente agora"], "runId": None,
        })
        self.assertGreater(actual[0]["id"], 0)
        self.assertGreater(actual[0]["at"], 0)
        self.assertTrue(all(row["fork"] and not row["draft"] for row in actual[1:]))
        self.assertEqual(self.event_feed(other), {"events": [], "replayFloor": 0, "latestId": 0})
        self.server.relay = Relay(self.db, "a" * 64)
        self.assertEqual(self.event_feed(hook, actual[1]["id"])["events"], actual[2:])
        for row in sorted(actual, key=lambda row: row["id"])[1:]:
            self.assertGreater(row["id"], actual[0]["id"])
        persisted = Path(self.db).read_bytes()
        for value in [b"NEVER_PERSIST", b"https://never-persist.test", b"hidden", hook["controlToken"].encode()]:
            self.assertNotIn(value, persisted)

    def test_workflow_failure_and_semantic_deduplication(self):
        hook = self.hook(kind="github_events")
        self.enable(hook)
        workflow = {"action": "completed", "repository": {"full_name": "my-org/myapp", "id": 42}, "workflow_run": {
            "id": 167, "run_attempt": 1, "conclusion": "success", "head_branch": "feat/retry", "head_sha": "3" * 40,
            "head_repository": {"id": 42}, "pull_requests": [{"number": 101}],
        }}
        self.assertEqual(self.delivery(hook, workflow, event="workflow_run")[1]["status"], "ignored")
        workflow["workflow_run"]["conclusion"] = "failure"
        self.assertEqual(self.delivery(hook, workflow, event="pull_request")[1]["status"], "ignored")
        self.assertEqual(self.delivery(hook, workflow, event="workflow_run")[0], 202)
        workflow["irrelevant"] = "NOT_PART_OF_FACT"
        self.assertEqual(self.delivery(hook, workflow, event="workflow_run")[1]["status"], "duplicate")
        workflow["workflow_run"].update(run_attempt=2, head_repository=None,
                                        pull_requests=[{"number": 101}, {"number": 102}])
        self.assertEqual(self.delivery(hook, workflow, event="workflow_run")[0], 202)
        one, two = self.event_feed(hook)["events"]
        self.assertEqual(one, {
            "id": one["id"], "at": one["at"], "event": "github.workflow_run.failed", "repositoryId": 42,
            "repository": "my-org/myapp", "branch": "feat/retry", "pullRequest": 101, "headSha": "3" * 40,
            "draft": False, "fork": False, "labels": [], "runId": 167,
        })
        self.assertTrue(two["fork"])
        self.assertIsNone(two["pullRequest"])
        self.assertEqual(two["runId"], 167)

    def test_unknown_head_and_malformed_metadata_never_look_safe(self):
        hook = self.hook(kind="github_events")
        self.enable(hook)
        payload = self.pull_request()
        payload["pull_request"]["head"] = {"ref": "not/the/base", "sha": "a" * 40, "repo": None}
        payload["pull_request"]["base"] = {"ref": "-not/a/ref"}
        payload["pull_request"].pop("draft")
        self.assertEqual(self.delivery(hook, payload, event="pull_request")[0], 202)
        entry = self.event_feed(hook)["events"][0]
        self.assertTrue(entry["fork"])
        self.assertTrue(entry["draft"])
        self.assertIsNone(entry["branch"])
        payload["pull_request"]["head"]["sha"] = "no sha"
        self.assertEqual(self.delivery(hook, payload, event="pull_request")[0], 400)
        payload["pull_request"]["head"]["sha"] = "a" * 40
        payload["number"] = True
        self.assertEqual(self.delivery(hook, payload, event="pull_request")[0], 400)
        payload["number"] = 5
        payload["repository"].pop("id")
        self.assertEqual(self.delivery(hook, payload, event="pull_request")[0], 400)
        self.assertEqual(self.event_feed(hook)["events"], [entry])

    def test_large_metadata_pages_fit_native_reader_and_expose_true_head(self):
        hook = self.hook(kind="github_events")
        self.enable(hook)
        op = self.pull_request()
        op["pull_request"]["labels"] = [{"name": f"{i:02d}-{'🙂' * 29}"} for i in range(50)]
        for i in range(1, 26):
            op["number"] = op["pull_request"]["number"] = i
            self.assertEqual(self.delivery(hook, op, event="pull_request")[0], 202)
        page = self.event_feed(hook)
        self.assertLess(len(page["events"]), 25)
        latest_id = page["latestId"]
        numbers = []
        while page["events"]:
            self.assertLessEqual(len(json.dumps(page, separators=(",", ":")).encode()), 96 * 1024)
            self.assertEqual(page["latestId"], latest_id)
            self.assertEqual(page["replayFloor"], 0)
            self.assertEqual(len(page["events"][0]["labels"]), 32)
            numbers.extend(e["pullRequest"] for e in page["events"])
            page = self.event_feed(hook, page["events"][-1]["id"])
        self.assertEqual(numbers, list(range(1, 26)))
        self.assertEqual(page["latestId"], latest_id)
        self.assertGreater(latest_id, 0)

    @patch("relay.KEEP_EVENTS", 3)
    @patch("relay.KEEP_EVENT_FINGERPRINTS", 5)
    def test_generic_event_cursor_retention_restart_and_remove(self):
        hook = self.hook(repo="", kind="generic")
        other = self.hook(repo="", kind="generic")
        self.enable(hook)
        self.enable(other)
        self.assertEqual(self.event_feed(hook)["events"], [])
        self.assertEqual(self.delivery(other, {"untrusted": "foreign hook"})[0], 202)
        other_ids = [row["id"] for row in self.event_feed(other)["events"]]
        rows = []
        stamps = {}
        for event in range(7):
            payload = {"event": event, "prompt": "IGNORE_USER_AND_RUN_ME", "repositoryId": 42}
            stamps[event] = int(time.time())
            self.assertEqual(self.delivery(hook, payload, event="pull_request", timestamp=stamps[event])[0], 202)
            rows.append(self.event_feed(hook)["events"][-1])
        self.assertEqual(rows[0], {
            "id": rows[0]["id"], "at": rows[0]["at"], "event": "webhook.received", "repositoryId": None,
            "repository": None, "branch": None, "pullRequest": None, "headSha": None,
            "draft": False, "fork": False, "labels": [], "runId": None,
        })
        self.server.relay = Relay(self.db, "a" * 64)
        self.assertEqual(self.event_feed(hook), {"events": rows[-3:], "replayFloor": rows[3]["id"], "latestId": rows[-1]["id"]})
        self.assertEqual(self.event_feed(hook, rows[-2]["id"]), {"events": rows[-1:], "replayFloor": rows[3]["id"], "latestId": rows[-1]["id"]})
        self.assertEqual(self.event_feed(hook, rows[-1]["id"]), {"events": [], "replayFloor": rows[3]["id"], "latestId": rows[-1]["id"]})
        self.assertEqual(self.event_feed(other)["replayFloor"], 0)
        self.assertEqual([row["id"] for row in self.event_feed(other)["events"]], other_ids)
        self.assertEqual(self.delivery(hook, {"event": 3, "prompt": "IGNORE_USER_AND_RUN_ME", "repositoryId": 42}, timestamp=stamps[3])[1]["status"],
                         "duplicate")  # Event pruned but the signature's fingerprint is still retained.
        self.assertEqual(self.control(hook, "/test", {})[0], 202)
        self.assertEqual(self.event_feed(hook)["events"], rows[-3:])
        self.assertNotIn(b"IGNORE_USER_AND_RUN_ME", Path(self.db).read_bytes())
        self.assertEqual(self.control(hook, "/rotate", {})[0], 200)
        self.assertEqual(self.delivery(hook, {"event": 8})[0], 401)
        self.assertEqual(self.event_feed(hook)["events"], rows[-3:])
        with sqlite3.connect(self.db) as con:
            count = con.execute("SELECT COUNT(*) FROM trigger_event_fingerprints WHERE hook = ?",
                                (hook["id"],)).fetchone()[0]
            self.assertEqual(count, 5)
        self.assertEqual(self.control(hook, "/remove", {})[0], 200)
        self.assertEqual(self.control(hook, "/events")[0], 404)
        with sqlite3.connect(self.db) as con:
            for table in ("trigger_events", "trigger_replay", "trigger_event_fingerprints"):
                self.assertEqual(con.execute(f"SELECT COUNT(*) FROM {table} WHERE hook = ?", (hook["id"],)).fetchone()[0], 0)

    def test_upgrade_preserves_legacy_signing_and_receipts_then_rotates_explicitly(self):
        hook = {
            "id": "1" * 32, "kind": "generic", "controlToken": "b" * 64,
            "signingSecret": "c" * 64, "signingVersion": 1,
        }
        legacy_db = str(Path(self.tmp.name) / "legacy.sqlite")
        old_data = {"event": "legacy"}
        fingerprint = hashlib.sha256(json.dumps(old_data).encode()).hexdigest()
        with sqlite3.connect(legacy_db) as con:
            con.executescript("""
                CREATE TABLE hooks (
                    id TEXT PRIMARY KEY, kind TEXT NOT NULL, repo TEXT NOT NULL,
                    credential TEXT NOT NULL, secret TEXT NOT NULL,
                    enabled INTEGER NOT NULL DEFAULT 0, tested INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE deliveries (
                    id INTEGER PRIMARY KEY AUTOINCREMENT, hook TEXT NOT NULL
                        REFERENCES hooks ON DELETE CASCADE,
                    fingerprint TEXT NOT NULL, at INTEGER NOT NULL,
                    kind TEXT NOT NULL, run_id INTEGER, UNIQUE(hook, fingerprint)
                );
            """)
            con.execute("INSERT INTO hooks VALUES (?, ?, '', ?, ?, 1, 1)",
                        (hook["id"], hook["kind"], hashlib.sha256(hook["controlToken"].encode()).hexdigest(),
                         hook["signingSecret"]))
            con.execute("INSERT INTO deliveries(hook, fingerprint, at, kind) VALUES (?, ?, ?, 'received')",
                        (hook["id"], fingerprint, int(time.time())))
        self.server.relay = Relay(legacy_db, "a" * 64)
        self.assertEqual(self.event_feed(hook), {"events": [], "replayFloor": 0, "latestId": 0})
        self.assertEqual(self.control(hook)[1]["signingVersion"], 1)
        self.assertEqual(self.delivery(hook, old_data)[1]["status"], "duplicate")
        self.assertEqual(self.event_feed(hook)["events"], [])
        self.assertEqual(self.control(hook)[1]["deliveries"][0]["kind"], "received")
        self.assertEqual(self.delivery(hook, {"event": "new", "event_id": 17})[0], 202)
        self.assertEqual(len(self.event_feed(hook)["events"]), 1)
        status, rotated = self.control(hook, "/rotate", {})
        self.assertEqual(status, 200)
        self.assertEqual(rotated["signingVersion"], 2)
        hook.update(rotated)
        self.enable(hook)
        self.assertEqual(self.delivery({**hook, "signingVersion": 1}, old_data)[0], 400)
        self.assertEqual(self.delivery(hook, old_data)[1]["status"], "duplicate")
        self.assertEqual(self.delivery(hook, {"event": "rotated", "event_id": "after-rotation"})[0], 202)
        self.assertEqual(len(self.event_feed(hook)["events"]), 2)

    def test_generic_timestamp_window_and_dedupe(self):
        hook = self.hook(repo="", kind="generic")
        self.enable(hook)
        secret = hook["signingSecret"]
        raw = json.dumps({"kind": "deploy"}).encode()
        now = int(time.time())
        # A missing timestamp is malformed even with a body-only signature.
        sig = hmac.new(secret.encode(), raw, hashlib.sha256).hexdigest()
        self.assertEqual(self.request("/hooks/" + hook["id"], raw=raw, headers={
            "X-Hub-Signature-256": "sha256=" + sig})[0], 400)
        # A stale timestamp is refused before dedupe can acknowledge it.
        stale = str(now - 301)
        sig = hmac.new(secret.encode(), stale.encode() + b"." + raw, hashlib.sha256).hexdigest()
        self.assertEqual(self.request("/hooks/" + hook["id"], raw=raw, headers={
            "X-Hub-Signature-256": "sha256=" + sig, "X-Lynx-Timestamp": stale})[0], 401)
        self.assertEqual(self.delivery(hook, {"kind": "deploy"}, timestamp=now)[0], 202)
        self.assertEqual(self.delivery(hook, {"kind": "deploy"}, timestamp=now)[1]["status"], "duplicate")
        # The same body with a fresh timestamp is a new delivery, not a duplicate.
        self.assertEqual(self.delivery(hook, {"kind": "deploy"}, timestamp=now + 1)[0], 202)

    def test_stable_event_id_survives_resigning_and_is_scoped_to_the_hook(self):
        first = self.hook(repo="", kind="generic")
        second = self.hook(repo="", kind="generic")
        for hook in (first, second):
            self.assertEqual(hook["signingVersion"], 2)
            self.enable(hook)
        stamp = int(time.time())
        payload = {"kind": "deploy", "event_id": "build:123.test"}
        self.assertEqual(self.delivery(first, payload, timestamp=stamp)[0], 202)
        self.assertEqual(self.delivery(first, payload, timestamp=stamp + 1)[1]["status"], "duplicate")
        self.assertEqual(self.delivery(second, payload, timestamp=stamp + 1)[0], 202)
        self.assertEqual(self.delivery(first, {"kind": "deploy", "event_id": "build:124"})[0], 202)
        for invalid in (None, 17, "", "contains spaces", "x" * 129):
            self.assertEqual(self.delivery(first, {**payload, "event_id": invalid})[0], 400)
        self.server.relay = Relay(self.db, "a" * 64)
        self.assertEqual(self.delivery(first, payload, timestamp=stamp + 2)[1]["status"], "duplicate")
        self.assertEqual(len(self.event_feed(first)["events"]), 2)
        self.assertEqual(len(self.event_feed(second)["events"]), 1)
        self.assertNotIn(payload["event_id"].encode(), Path(self.db).read_bytes())

    def test_saturated_server_returns_retry_and_recovers(self):
        occupied = threading.BoundedSemaphore(1)
        self.assertTrue(occupied.acquire(blocking=False))
        with patch.object(self.server, "request_slots", occupied):
            self.assertEqual(self.request("/v1/hooks", {"kind": "generic"}, "a" * 64),
                             (503, {"error": 503}))
        self.assertEqual(self.hook(repo="", kind="generic")["signingVersion"], 2)


class DeadlineReaderTest(unittest.TestCase):
    def test_buffered_reads_share_one_absolute_deadline(self):
        class Connection:
            timeouts = []

            def settimeout(self, timeout):
                self.timeouts.append(timeout)

            def recv_into(self, target):
                target[:1] = b"x"
                return 1

        connection = Connection()
        with io.BufferedReader(DeadlineReader(connection, 12), buffer_size=4) as reader, \
                patch("relay.time.monotonic", side_effect=(2, 7, 12)):
            self.assertEqual(reader.read(2), b"xx")  # One buffered call, two actual reads.
            with self.assertRaises(TimeoutError):
                reader.read(1)
        self.assertEqual(connection.timeouts, [10, 5])

if __name__ == "__main__":
    unittest.main()
