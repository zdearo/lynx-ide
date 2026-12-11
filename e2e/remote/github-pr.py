#!/usr/bin/env python3
"""Exercise Lynx Server pull requests over real localhost SSH. Never contacts GitHub."""

from contextlib import ExitStack

from stdio_fixture import Server

import argparse
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
BRANCH = "feat/ssh-pr"
JOB = "https://github.com/lynx-fixture/sandbox/actions/runs/23/job/781"
URL = "https://github.com/lynx-fixture/sandbox/pull/7"
ORIGIN = "git@github.com:lynx-fixture/sandbox.git"
SHA_OTHER = "b" * 40
FIXTURE = HERE / "ssh-fixture.py"

class Session:
    def __init__(self, metadata, name, cleanup):
        host = metadata["hosts"][name]
        self.home = Path(host["home"])
        self.root = host["root"]
        self.host = host["alias"]
        self.ssh = str(Path(metadata["path"]) / "ssh")
        self.server = Server(metadata, self.host)
        cleanup.callback(self.server.close)
        self.local_env = {
            **os.environ, "GH_TOKEN": "never-forward-this-test-marker",
            "GITHUB_TOKEN": "never-forward-this-second-test-marker",
        }

    def command(self, args, data=None):
        out = subprocess.run(
            [self.ssh, "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oForwardAgent=no",
             "-oClearAllForwardings=yes", "--", self.host, args],
            input=data, capture_output=True, env=self.local_env, check=False, timeout=40,
        )
        assert out.returncode == 0, out.stderr.decode("utf-8", "replace")
        return out.stdout.decode("utf-8")

    def git(self, *args):
        return self.command(shlex.join(["git", "-C", self.root, *args])).strip()

    def inspect(self):
        self.identity = self.server.call({"request": "inspect", "path": self.root})["Ok"]

    def operation(self, action, /, *, identity=None, **args):
        if action == "createPr":
            args = {"request": args}
        if action in ("resolve", "unresolve"):
            args["resolved"] = action == "resolve"
            action = "resolve"
        return self.server.call({
            "request": "worktree", "checkout": identity or self.identity,
            "operation": {"method": action, **args},
        })

    def data(self, action, /, **args):
        result = self.operation(action, **args)
        assert "Ok" in result, (action, result)
        return result["Ok"]

    def error(self, action, kind, /, **args):
        result = self.operation(action, **args)
        assert result.get("Err", {}).get("kind") == kind, (action, kind, result)
        return result["Err"]["message"]


def exercise(metadata, cleanup):
    alpha = Session(metadata, "alpha", cleanup)
    beta = Session(metadata, "beta", cleanup)
    gh = Path(metadata["path"]) / "gh"
    shutil.copyfile(HERE / "fake-gh.py", gh)
    gh.chmod(0o700)
    for host in (alpha, beta):
        # scp-style origin only. Fixture SSH resolves every other name to a closed loopback port,
        # so not even an accidentally attempted Git push could contact github.com.
        host.git("remote", "add", "origin", ORIGIN)
        base = host.git("rev-parse", "HEAD")
        host.git("update-ref", "refs/remotes/origin/main", base)
        host.git("symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main")
        host.git("switch", "-q", "-c", BRANCH)
        host.git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                 "commit", "--allow-empty", "-qm", "Improve SSH worktree Git panel")
        host.inspect()
    state_path = alpha.home / ".lynx-test-gh.json"
    head = alpha.git("rev-parse", "HEAD")
    state_path.write_text(json.dumps({"head": head, "resolved": False, "writes": []}),
                          encoding="utf-8")

    def state():
        return json.loads(state_path.read_text(encoding="utf-8"))

    assert alpha.data("pr") is None, "fork PR with same branch must not win"
    assert "not logged in" in beta.error("pr", "ghNotLoggedIn")
    assert alpha.data("prForm") == {
        "headBranch": BRANCH, "remote": "origin", "bases": ["main"], "defaultBase": "main",
        "needsPush": True, "suggestedTitle": "Improve SSH worktree Git panel",
    }
    alpha.error("createPr", "invalidPullRequest", base=BRANCH, title="No same branch",
                body="", draft=True)
    assert state()["writes"] == []

    # Simulate a branch already published by the independently tested Git transport.
    alpha.git("update-ref", f"refs/remotes/origin/{BRANCH}", head)
    alpha.git("branch", f"--set-upstream-to=origin/{BRANCH}", BRANCH)
    assert not alpha.data("prForm")["needsPush"]
    title = "-- Draft with accents: revisão"
    body = "Detailed description\n\nKeep Markdown and café."
    assert alpha.data("createPr", base="main", title=title, body=body, draft=True) == {"url": URL}
    assert state()["writes"][-1] == {"mutation": "create", "title": title, "body": body}
    alpha.error("createPr", "pullRequestExists", base="main", title="Duplicate", body="", draft=True)
    pr = alpha.data("pr")
    assert pr["number"] == 7 and pr["headSha"] == head and pr["isDraft"]
    assert pr["checks"][0]["detailsUrl"] == JOB
    assert alpha.data("mergeMethods") == ["squash", "merge"]
    alpha.error("prFiles", "changeRefused", number=7, head=SHA_OTHER, page=1)
    alpha.error("prFiles", "changeRefused", number=91, head=head, page=1)
    files = alpha.data("prFiles", number=7, head=head, page=1)["files"]
    assert files[0]["filename"] == "README.md" and "+Updated" in files[0]["patch"]

    discussion = alpha.data("prDiscussion", number=7)
    assert discussion["comments"][0]["author"] == "reviewer"
    thread = discussion["threads"][0]
    assert thread["id"] == "PRRT_fixturE" and thread["comments"][0]["body"] == "Inline review"
    alpha.error("prComment", "changeRefused", number=91, body="Wrong PR")
    alpha.error("reply", "changeRefused", thread="PRRT_wrong", body="Wrong thread")
    alpha.error("prComment", "changeRefused", number=7, body="  ")
    assert len(state()["writes"]) == 1
    alpha.data("prComment", number=7, body="Nice work, João.\nNo local token.")
    alpha.data("reply", thread="PRRT_fixturE", body="Processed on the host.")
    alpha.data("resolve", thread="PRRT_fixturE")
    assert state()["resolved"]
    alpha.data("unresolve", thread="PRRT_fixturE")
    assert not state()["resolved"]

    alpha.error("checkLog", "changeRefused", detailsUrl=JOB.replace("781", "782"), failedOnly=True)
    log = alpha.data("checkLog", detailsUrl=JOB, failedOnly=True)
    assert log["truncated"] and "FINAL-FAILED-STEP" in log["text"]
    assert "START-SHOULD-BE-TRUNCATED" not in log["text"]
    assert len(log["text"].encode("utf-8")) <= 500_000

    for kind in ("markReady", "markDraft", "markReady", "close", "reopen"):
        alpha.data("prAction", number=7, action={"kind": kind})
        record = alpha.data("pr")
        if kind in ("markDraft", "markReady"):
            assert record["isDraft"] is (kind == "markDraft")
        if kind in ("close", "reopen"):
            assert record["state"] == {"close": "closed", "reopen": "open"}[kind]

    merge = {"kind": "merge", "method": "squash", "auto": False}
    writes = len(state()["writes"])
    alpha.error("prAction", "changeRefused", number=7, action=merge)
    alpha.error("prAction", "changeRefused", number=7, head=SHA_OTHER, action=merge)
    alpha.error("prAction", "changeRefused", number=91, head=head, action=merge)
    error = alpha.error("prAction", "gitHub", number=7, head=head, action=merge)
    assert "required check" in error and len(state()["writes"]) == writes
    alpha.data("prAction", number=7, head=head, action={**merge, "auto": True})
    assert alpha.data("pr")["autoMerge"] is True
    before = state()
    before["pr"]["mergeStateStatus"] = "CLEAN"
    state_path.write_text(json.dumps(before), encoding="utf-8")
    alpha.data("prAction", number=7, head=head, action=merge)
    assert alpha.data("pr")["state"] == "merged"

    alpha.error("pr", "changeRefused", identity={**alpha.identity, "gitIdentity": "0:0"})
    assert [change["mutation"] for change in state()["writes"]] == [
        "create", "comment", "reply", "resolve", "unresolve",
        "ready", "draft", "ready", "close", "reopen", "autoMerge", "merge",
    ]
    assert alpha.git("rev-parse", "HEAD") == head
    assert alpha.git("status", "--porcelain") == ""


def run():
    with tempfile.TemporaryDirectory(prefix="lynx-github-pr-") as temp:
        directory = Path(temp) / "fixture"
        log = Path(temp) / "ssh.log"
        with log.open("w", encoding="utf-8") as output:
            fixture = subprocess.Popen(
                [sys.executable, str(FIXTURE), "--dir", str(directory), "--allow-git-origin"],
                stdout=output, stderr=subprocess.STDOUT,
            )
        try:
            metadata = directory / "fixture.json"
            for _ in range(200):
                if metadata.exists() and metadata.stat().st_size > 0:
                    break
                if fixture.poll() is not None:
                    raise RuntimeError(log.read_text(encoding="utf-8"))
                time.sleep(0.05)
            with ExitStack() as cleanup:
                exercise(json.loads(metadata.read_text(encoding="utf-8")), cleanup)
        finally:
            fixture.terminate()
            fixture.wait(timeout=5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    run()
    print("PASS: hosted gh routes, scoped PR creation/mutations, versioned files, review threads,"
          " check-log truncation and branch rules over authenticated SSH; no GitHub requests.")
