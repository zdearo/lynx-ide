#!/usr/bin/env python3
"""Exercise the app's GitHub helper over real localhost SSH. Never contacts GitHub."""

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
REMOTE = HERE.parents[1] / "src-tauri" / "src" / "remote"
BRANCH = "feat/ssh-pr"
JOB = "https://github.com/lynx-fixture/sandbox/actions/runs/23/job/781"
URL = "https://github.com/lynx-fixture/sandbox/pull/7"
ORIGIN = "git@github.com:lynx-fixture/sandbox.git"
SHA_OTHER = "b" * 40
FIXTURE = HERE / "ssh-fixture.py"

# Same split code/data framing as the production Rust request helper for >24 KiB payloads.
LOADER = ("import io,json,sys; code,data=json.loads(sys.stdin.buffer.read(16777217)); "
          "sys.stdin=io.TextIOWrapper(io.BytesIO(json.dumps(data).encode('ascii'))); "
          "exec(compile(code,'<lynx-remote>','exec'))")


class Session:
    def __init__(self, metadata, name):
        host = metadata["hosts"][name]
        self.home = Path(host["home"])
        self.root = host["root"]
        self.host = host["alias"]
        self.ssh = str(Path(metadata["path"]) / "ssh")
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

    def request(self, helper, data):
        scrubbed = "GH_REPO=wrong/repo GH_HOST=invalid.invalid GH_DEBUG=api GH_FORCE_TTY=1"
        remote_command = f"{scrubbed} exec python3 -I -u -c {shlex.quote(LOADER)}"
        out = self.command(remote_command, json.dumps([helper, data]).encode("ascii"))
        return json.loads(out)["result"]

    def inspect(self):
        self.identity = self.request((REMOTE / "project.py").read_text(encoding="utf-8"),
                                     {"operation": "inspectCheckout", "path": self.root})

    def operation(self, action, /, *, identity=None, **args):
        return self.request(HELPER, {
            "operation": "worktreeGit", "checkout": identity or self.identity,
            "action": action, "args": args,
        })

    def data(self, action, /, **args):
        result = self.operation(action, **args)
        assert "data" in result, (action, result)
        return result["data"]

    def error(self, action, kind, /, **args):
        result = self.operation(action, **args)
        assert result.get("error", {}).get("kind") == kind, (action, kind, result)
        return result["error"]["message"]


HELPER = "\n".join((REMOTE / name).read_text(encoding="utf-8")
                   for name in ("git_actions.py", "bootstrap.py", "project.py"))


def exercise(metadata):
    alpha = Session(metadata, "alpha")
    beta = Session(metadata, "beta")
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
    assert "SSH host" in beta.error("pr", "ghNotLoggedIn")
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
    assert pr["number"] == 7 and pr["headRefOid"] == head and pr["isDraft"]
    assert pr["statusCheckRollup"][0]["detailsUrl"] == JOB
    assert alpha.data("mergeMethods") == {
        "mergeCommitAllowed": True, "squashMergeAllowed": True, "rebaseMergeAllowed": False,
    }
    alpha.error("prFiles", "changeRefused", number=7, head=SHA_OTHER, page=1)
    alpha.error("prFiles", "changeRefused", number=91, head=head, page=1)
    files = json.loads(alpha.data("prFiles", number=7, head=head, page=1))
    assert files[0]["filename"] == "README.md" and "+Updated" in files[0]["patch"]

    discussion = alpha.data("prDiscussion", number=7)
    assert json.loads(discussion["view"])["comments"][0]["author"]["login"] == "reviewer"
    assert "PRRT_fixturE" in discussion["threads"] and "Inline review" in discussion["threads"]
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
            assert record["state"] == {"close": "CLOSED", "reopen": "OPEN"}[kind]

    merge = {"kind": "merge", "method": "squash", "auto": False}
    writes = len(state()["writes"])
    alpha.error("prAction", "changeRefused", number=7, action=merge)
    alpha.error("prAction", "changeRefused", number=7, head=SHA_OTHER, action=merge)
    alpha.error("prAction", "changeRefused", number=91, head=head, action=merge)
    error = alpha.error("prAction", "pullRequest", number=7, head=head, action=merge)
    assert "branch rules" in error and len(state()["writes"]) == writes
    alpha.data("prAction", number=7, head=head, action={**merge, "auto": True})
    assert alpha.data("pr")["autoMergeRequest"] is not None
    before = state()
    before["pr"]["mergeStateStatus"] = "CLEAN"
    state_path.write_text(json.dumps(before), encoding="utf-8")
    alpha.data("prAction", number=7, head=head, action=merge)
    assert alpha.data("pr")["state"] == "MERGED"

    alpha.error("pr", "git", identity={**alpha.identity, "gitIdentity": "0:0"})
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
            exercise(json.loads(metadata.read_text(encoding="utf-8")))
        finally:
            fixture.terminate()
            fixture.wait(timeout=5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    run()
    print("PASS: hosted gh routes, scoped PR creation/mutations, versioned files, review threads,"
          " check-log truncation and branch rules over authenticated SSH; no GitHub requests.")
