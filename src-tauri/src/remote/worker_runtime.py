"""Private, per-session runner and reporter on the SSH host. No listener or local app token."""
import contextlib
import json
import os
from pathlib import Path
import re
import sqlite3
import stat
import subprocess
import sys

HERE = Path(__file__).resolve().parent
NAMES = {
    "SessionStart": "session_start", "UserPromptSubmit": "user_prompt_submit",
    "PreToolUse": "pre_tool_use", "PostToolUse": "post_tool_use",
    "PermissionRequest": "permission_request", "Stop": "stop", "Interrupt": "interrupt",
    "SessionEnd": "session_end",
}
OMP = {"session_start", "agent_start", "agent_end", "agent_settled", "session_shutdown",
       "tool_call", "tool_execution_start", "tool_approval_requested", "tool_approval_resolved"}


@contextlib.contextmanager
def journal():
    connection = sqlite3.connect(HERE / "events.sqlite3", timeout=2)
    try:
        with connection:
            yield connection
    finally:
        connection.close()


def enqueue(data):
    with journal() as connection:
        # Claim the write lock before checking capacity/deduplicating.
        connection.execute("BEGIN IMMEDIATE")
        new = json.dumps(data, ensure_ascii=True, separators=(",", ":"))
        if data["kind"] == "hook":
            value = json.dumps(data["payload"], ensure_ascii=True, separators=(",", ":"))
            last = connection.execute("SELECT payload FROM latest_hook WHERE slot=1").fetchone()
            if last and last[0] == value:
                return
            connection.execute("INSERT OR REPLACE INTO latest_hook(slot, payload) VALUES (1, ?)", (value,))
        count = connection.execute("SELECT COUNT(*) FROM events").fetchone()[0]
        # Reserve entries for explicit reports and the process-exit signal.
        if count >= (512 if data["kind"] == "hook" else 528 if data["kind"] == "report" else 529):
            raise RuntimeError("The Lynx worker's status queue is full.")
        connection.execute("INSERT INTO events(data) VALUES (?)", (new,))
    # Only notify after the transaction committed. One byte means "read the
    # journal": it carries neither an event nor permission to acknowledge one.
    try:
        pipe = os.open(HERE / "event-wake", os.O_WRONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
        try:
            metadata = os.fstat(pipe)
            if stat.S_ISFIFO(metadata.st_mode) and metadata.st_uid == os.getuid() and not metadata.st_mode & 0o077:
                os.write(pipe, b"!")
        finally:
            os.close(pipe)
    except OSError:
        # No subscriber during disconnection (or an already queued wake).
        # The journal is sufficient to replay everything on reconnect.
        pass


def hook(harness):
    raw = sys.stdin.buffer.read(1024 * 1024 + 1)
    if len(raw) > 1024 * 1024:
        return
    data = json.loads(raw)
    if not isinstance(data, dict):
        return
    if harness == "opencode":
        raw_properties = data.get("properties")
        if data.get("type") != "lynx.session.status" or not isinstance(raw_properties, dict):
            return
        state = raw_properties.get("state")
        if state not in ("ready", "working", "needsYou", "finished", "unknown"):
            return
        payload = {"type": data["type"], "properties": {"state": state}}
        root = raw_properties.get("sessionID")
        if isinstance(root, str) and re.fullmatch(r"[A-Za-z0-9_-]{1,128}", root):
            payload["properties"]["sessionID"] = root
    else:
        name = data.get("hook_event_name")
        if not isinstance(name, str) or name not in (OMP if harness == "omp" else NAMES):
            return
        payload = {"hook_event_name": name}
        for key in ("session_id", "source", "tool_name"):
            value = data.get(key)
            if isinstance(value, str) and len(value) <= 128:
                payload[key] = value
    enqueue({"kind": "hook", "payload": payload})


def report(arguments):
    if len(arguments) != 2 or arguments[0] not in ("done", "failed"):
        raise RuntimeError('Usage: lynx-report done|failed "Summary"')
    summary = arguments[1].strip()
    if not 1 <= len(summary) <= 4000 or any(ord(c) < 32 and c not in "\n\t" for c in summary):
        raise RuntimeError("A report needs a summary of 1 to 4000 characters.")
    enqueue({"kind": "report", "outcome": arguments[0], "summary": summary})
    print("Report queued for the team.")


def open_registered_checkout(expected):
    path = expected["path"]
    common = expected["gitCommonDir"]
    if os.path.realpath(path) != path or os.path.realpath(common) != common:
        raise RuntimeError("The registered worktree path changed.")
    flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
    descriptor = os.open(path, flags)
    try:
        # Run from the opened directory rather than following a newly swapped
        # path when the agent is actually started.
        os.fchdir(descriptor)
        env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_NO_LAZY_FETCH="1")
        values = subprocess.check_output([
            "git", "--no-optional-locks", "-c", "core.fsmonitor=false", "rev-parse",
            "--show-toplevel", "--path-format=absolute", "--git-common-dir",
        ], env=env, timeout=8, text=True).splitlines()
        metadata = os.stat(common, follow_symlinks=False)
        if values != [path, common] or f"{metadata.st_dev}:{metadata.st_ino}" != expected["gitIdentity"]:
            raise RuntimeError("The checkout no longer belongs to this worker.")
    finally:
        os.close(descriptor)


def start():
    # Even accidental repeated entry in the shell must not launch the same task twice.
    with (HERE / "launch.lock").open("x"):
        pass
    config = json.loads((HERE / "launch.json").read_text())
    prompt_path = HERE / "prompt.txt"
    prompt = prompt_path.read_text()
    prompt_path.unlink()
    environment = dict(os.environ)
    environment["PATH"] = str(HERE) + os.pathsep + environment.get("PATH", os.defpath)
    environment["LYNX_SESSION_ID"] = HERE.name
    if config["harness"] == "opencode":
        # Adds a small plugin from this worker's directory without changing the user's config.
        environment["OPENCODE_CONFIG_DIR"] = str(HERE / "opencode-profile")
    flags = config["flags"]
    if config["harness"] == "opencode":
        flags += ["--prompt", prompt]
    else:
        flags += ["--", prompt]
    status = 126
    try:
        open_registered_checkout(config["checkout"])
        status = subprocess.call([config["cli"], *flags], env=environment)
    finally:
        enqueue({"kind": "exit", "code": status})
    return status if status >= 0 else 128 - status


if __name__ == "__main__":
    try:
        if sys.argv[1] == "run":
            sys.exit(start())
        if len(sys.argv) == 4 and sys.argv[1:3] == ["hook", "--agent-hook"]:
            hook(sys.argv[3])
        elif sys.argv[1] == "report":
            report(sys.argv[2:])
        else:
            sys.exit(2)
    except (RuntimeError, OSError, ValueError, sqlite3.Error, subprocess.SubprocessError) as error:
        print(f"Lynx worker: {error}", file=sys.stderr)
        sys.exit(1)
