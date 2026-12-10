#!/usr/bin/env python3
"""Test bounded Lynx Git operations against the disposable authenticated SSH fixture.

Start e2e/remote/ssh-fixture.py --allow-git-write --dir <fresh directory>,
then pass its fixture.json. Only local fixture repositories are changed.
"""
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys


def command(argv, **kwargs):
    return subprocess.run(argv, text=True, capture_output=True, check=True, **kwargs).stdout.strip()


def run(metadata_path):
    data = json.loads(metadata_path.read_text())
    origin = data["gitOrigin"]
    alpha = data["hosts"]["alpha"]["alias"]
    beta = data["hosts"]["beta"]["alias"]
    if not origin.get("writable") or not origin["url"].startswith("fixture@lynx-fixture-origin:"):
        raise ValueError("Start the disposable loopback fixture with --allow-git-write first.")
    base = Path(__file__).resolve().parents[2] / "src-tauri" / "src" / "remote"
    shell = "exec python3 -I -u -c "
    env = {**os.environ, "PATH": os.pathsep.join((str(metadata_path.parent / "bin"), os.environ["PATH"]))}
    # Same source/data loader and concatenated helper source as project::request_with.
    loader = "import io,json,sys; code,data=json.loads(sys.stdin.buffer.read(16777217)); sys.stdin=io.TextIOWrapper(io.BytesIO(json.dumps(data).encode('ascii'))); exec(compile(code,'<lynx-remote>','exec'))"

    def request(host, helper_names, request, *, error=None):
        helper = "\n".join((base / f"{name}.py").read_text() for name in helper_names)
        raw = command(
            ["ssh", "-T", "-o", "BatchMode=yes", "-o", "ClearAllForwardings=yes",
             "-o", "ForwardAgent=no", "--", host, shell + shlex.quote(loader)],
            input=json.dumps([helper, request]), env=env, timeout=30,
        )
        body = json.loads(raw)
        if not error:
            assert "result" in body, body
            payload = body["result"]
            if request["operation"] == "worktreeGit":
                assert "data" in payload, payload
                return payload["data"]
            return payload
        assert body.get("result", {}).get("error", {}).get("kind") == error, body

    def git_action(host, checkout, name, *, error=None, **args):
        return request(host, ["git_actions", "bootstrap", "project"], {
            "operation": "worktreeGit", "checkout": checkout,
            "action": name, "args": args,
        }, error=error)

    def ui(host, checkout, name, **args):
        return request(host, ["ui", "project"], {
            "operation": "worktreeUi", "checkout": checkout,
            "action": name, "args": args,
        })["data"]

    def bootstrap(host, name, branch=None, source=None):
        return request(host, ["bootstrap", "project"], {
            "operation": name, "origin": origin["url"], "publishedBase": source,
            "branch": branch, "expectedBase": None,
        })

    def action(name, **args):
        return git_action(alpha, checkout, name, **args)

    def origin_ref(ref):
        return command(["git", "-C", origin["root"], "rev-parse", ref])

    def commit(host, checkout, message, **kwargs):
        return git_action(host, checkout, "commit", message=message,
                          amend=False, allowPushed=False, **kwargs)

    baseline = origin_ref("refs/heads/main")
    branch = "feature/panel-ssh-git"
    checkout = bootstrap(alpha, "bootstrapWorktree", branch, "main")
    beta_main = bootstrap(beta, "cloneProject")
    assert git_action(beta, beta_main, "branch")["upstream"] == "origin/main"
    root = Path(checkout["path"])
    hook = Path(checkout["gitCommonDir"]) / "hooks" / "pre-commit"
    hook.parent.mkdir(exist_ok=True)
    hook.write_text("#!/bin/sh\nexit 1\n")
    hook.chmod(0o755)

    (root / "test.txt").write_text("alpha\n")
    ui(alpha, checkout, "stage", paths=["test.txt"])
    commit(alpha, checkout, "Blocked by real hook\n", error="git")
    assert command(["git", "-C", str(root), "rev-parse", "HEAD"]) == baseline
    hook.unlink()
    commit(alpha, checkout, "Implement feature\n\n# Keep this comment\n")
    assert action("lastMessage") == {
        "summary": "Implement feature", "description": "# Keep this comment",
    }
    assert command(["git", "-C", str(root), "log", "-1", "--format=%an"]) == "SSH Fixture alpha"
    assert action("branch")["upstream"] is None
    action("push")
    assert action("branch")["upstream"] == f"origin/{branch}"
    published = origin_ref(f"refs/heads/{branch}")
    assert published != baseline
    assert origin_ref("refs/heads/main") == baseline
    action("commit", message="Refuse rewrite of published commit\n",
           amend=True, allowPushed=False, error="changeRefused")
    assert bootstrap(alpha, "bootstrapWorktree", branch, "main")["head"] == published

    # Confirmed amend still cannot use an ordinary push. A guarded force-with-lease
    # is permitted only when the remote only holds the locally rewritten commit.
    action("commit", message="Approved rewrite\n", amend=True, allowPushed=True)
    assert action("branch")["rewritten"]
    action("push", error="git")
    action("forcePush")
    assert origin_ref(f"refs/heads/{branch}") != published
    assert action("branch")["ahead"] == 0

    # Same origin and branch, but a distinct authenticated host and checkout.
    peer = bootstrap(beta, "bootstrapWorktree", branch, branch)
    assert peer["gitIdentity"] != checkout["gitIdentity"]
    peer_root = Path(peer["path"])
    (peer_root / "peer.txt").write_text("beta\n")
    ui(beta, peer, "stage", paths=["peer.txt"])
    commit(beta, peer, "Publish from beta\n")
    git_action(beta, peer, "push")
    assert not (root / "peer.txt").exists()
    action("fetch")
    assert action("branch")["behind"] == 1
    (root / "dirty.txt").write_text("unsaved files on alpha\n")
    action("pull", kind="fastForward", error="changeRefused")
    root.joinpath("dirty.txt").unlink()
    action("pull", kind="fastForward")
    assert (root / "peer.txt").read_text() == "beta\n"
    assert Path(beta_main["path"]).joinpath("peer.txt").exists() is False

    # Independent edits to the same path diverge. A failed rebase is aborted
    # without losing the alpha checkout's work or touching the origin again.
    for host, tree, value in ((alpha, checkout, "mine\n"), (beta, peer, "theirs\n")):
        (Path(tree["path"]) / "test.txt").write_text(value)
        ui(host, tree, "stage", paths=["test.txt"])
        commit(host, tree, f"Changed on {host}\n")
    git_action(beta, peer, "push")
    peer_tip = origin_ref(f"refs/heads/{branch}")
    action("fetch")
    sync = action("branch")
    assert (sync["ahead"], sync["behind"], sync["rewritten"]) == (1, 1, False)
    action("forcePush", error="changeRefused")
    action("pull", kind="fastForward", error="git")
    action("pull", kind="rebase", error="git")
    assert (root / "test.txt").read_text() == "mine\n"
    assert not command(["git", "-C", str(root), "status", "--porcelain"])
    assert origin_ref(f"refs/heads/{branch}") == peer_tip
    assert origin_ref("refs/heads/main") == baseline

    # A fallback isn't allowed, even for the same path or another local repository.
    git_action(beta, {**peer, "path": checkout["path"]}, "push", error="git")
    bad = {**checkout, "gitIdentity": "0:0"}
    git_action(alpha, bad, "commit", message="Wrong checkout", amend=False, allowPushed=False, error="git")
    print("PASS: authenticated SSH Git hook/identity, commit/amend, explicit push, lease, "
          "fetch, dirty fast-forward refusal, clean pull, conflict rollback, host isolation")


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve())
