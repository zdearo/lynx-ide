import hashlib
import hmac
import json
import tempfile
import threading
import unittest
import urllib.error
import urllib.request
from pathlib import Path

from relay import Handler, HTTPServer, Relay


class LoopbackRelayTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.db = str(Path(self.tmp.name) / "relay.sqlite")
        self.server = HTTPServer(("127.0.0.1", 0), Handler)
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

    def hook(self, repo="My-Org/MyApp"):
        status, hook = self.request("/v1/hooks", {"kind": "github", "repo": repo}, "a" * 64)
        self.assertEqual(status, 201)
        return hook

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
        signed = hmac.new(hook["signingSecret"].encode(), raw, hashlib.sha256).hexdigest()
        self.assertEqual(self.request("/hooks/" + hook["id"], raw=raw, headers={
            "X-Hub-Signature-256": "sha256=" + signed})[0], 202)
        status, history = self.request(ctl, token=key)
        self.assertEqual(status, 200)
        self.assertEqual(list(history["deliveries"][0]), ["id", "at", "kind", "runId"])
        self.assertNotIn(b"untrusted action", Path(self.db).read_bytes())


if __name__ == "__main__":
    unittest.main()
