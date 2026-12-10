"""Host-side worker launch bundles and bounded event outbox, called only over SSH."""

import shlex
import re
import sqlite3

WORKER_RUN = re.compile(r"lynx-worker-[A-Za-z0-9_-]{8,64}")
WORKER_BRANCH = re.compile(r"lynx-task-[a-f0-9]{8}")
HARNESS_EXECUTABLES = ("claude", "codex", "opencode", "omp")
WORKER_EVENTS = {
    "SessionStart": "session_start", "UserPromptSubmit": "user_prompt_submit",
    "PreToolUse": "pre_tool_use", "PostToolUse": "post_tool_use",
    "PermissionRequest": "permission_request", "Stop": "stop",
    "Interrupt": "interrupt", "SessionEnd": "session_end",
}


def worker_parent(create=False):
    folder = os.path.join(os.path.expanduser("~"), ".lynx-ssh-workers")
    if create:
        os.makedirs(folder, mode=0o700, exist_ok=True)
    metadata = os.stat(folder, follow_symlinks=False)
    if not stat.S_ISDIR(metadata.st_mode) or metadata.st_uid != os.getuid() or metadata.st_mode & 0o077:
        reject("Lynx's worker directory on the SSH host must be private to its owner.")
    return folder


def worker_dir(run):
    if not isinstance(run, str) or not WORKER_RUN.fullmatch(run):
        reject("Invalid SSH worker identifier.")
    folder = os.path.join(worker_parent(), run)
    metadata = os.stat(folder, follow_symlinks=False)
    if not stat.S_ISDIR(metadata.st_mode) or metadata.st_uid != os.getuid() or metadata.st_mode & 0o077:
        reject("The SSH worker's event directory is not private.")
    return folder


def worker_file(folder, name, text, mode=0o600):
    path = os.path.join(folder, name)
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, mode)
    with os.fdopen(descriptor, "w", encoding="utf-8") as file:
        file.write(text)
    return path


def worker_cli(harness):
    if harness not in HARNESS_EXECUTABLES:
        reject("Unknown SSH worker CLI.")
    cli = shutil.which(harness)
    if not cli:
        reject(f"Install {harness} and sign into it on the selected SSH host first.")
    return os.path.abspath(cli)


def worker_settings(harness, request, folder, relay, flags):
    hook_command = shlex.quote(relay) + " --agent-hook " + harness
    events = WORKER_EVENTS
    if harness == "claude":
        settings = {}
        if request["unattended"]:
            # Same unattended startup settings as the local Claude worker.
            settings.update(skipDangerousModePermissionPrompt=True, tui="default")
        # Current CLI, same event names used by the Lynx managed hook installer.
        settings["hooks"] = {
            name: [{"hooks": [{"type": "command", "command": hook_command, "timeout": 3}]}]
            for name in events if name != "Interrupt"
        }
        flags.extend(("--settings", worker_file(folder, "claude-settings.json", json.dumps(settings))))
    elif harness == "codex":
        # Scope both definitions and their exact trust hashes to this CLI launch.
        # Never grant trust broadly, edit the host's config, or copy CODEX_HOME.
        flags.extend(("-c", "features.hooks=true"))
        trust = []
        for name, label in events.items():
            handler = {"type": "command", "command": hook_command, "timeout": 3}
            identity = {"event_name": label, "hooks": [{**handler, "async": False}]}
            digest = hashlib.sha256(json.dumps(identity, sort_keys=True, separators=(",", ":"),
                                                ensure_ascii=False).encode()).hexdigest()
            flags.extend(("-c", "hooks." + name + "=[{hooks=[{type=\"command\",command="
                          + json.dumps(hook_command, ensure_ascii=False) + ",timeout=3}]}]"))
            key = "/<session-flags>/config.toml:" + label + ":0:0"
            trust.append(json.dumps(key) + '={trusted_hash="sha256:' + digest + '"}')
        flags.extend(("-c", "hooks.state={" + ",".join(trust) + "}"))
    elif harness == "opencode":
        base = os.path.join(folder, "opencode-profile", "plugins")
        tui = os.path.join(base, "lynx-agent-status-tui")
        os.makedirs(tui, mode=0o700)
        source = request["pluginSource"].replace('"__LYNX_RELAY_PATH__"', json.dumps(relay))
        worker_file(base, "lynx-agent-status.js", source)
        worker_file(tui, "tui.js", source)
    elif harness == "omp":
        source = request["pluginSource"].replace('"__LYNX_RELAY_PATH__"', json.dumps(relay))
        flags.extend(("--extension", worker_file(folder, "omp-extension.ts", source)))


def worker_prepare(request):
    bound_path(request["checkout"])
    harness = request["harness"]
    cli = worker_cli(harness)
    flags = request["flags"]
    if (not isinstance(flags, list) or len(flags) > 12
            or not all(isinstance(flag, str) and 0 < len(flag) <= 120
                       and re.fullmatch(r"[A-Za-z0-9_@.=:/-]+", flag) for flag in flags)):
        reject("Invalid worker launch settings.")
    prompt = request["prompt"]
    if not isinstance(prompt, str) or not prompt or len(prompt.encode()) > 65536:
        reject("The worker prompt exceeds 64 KiB.")
    previous_umask = os.umask(0o077)
    folder = tempfile.mkdtemp(prefix="lynx-worker-", dir=worker_parent(create=True))
    try:
        runtime = worker_file(folder, "runner.py", request["runtimeSource"])
        wrapper = "#!/bin/sh\nexec python3 -I " + shlex.quote(runtime)
        relay = worker_file(folder, "relay", wrapper + ' hook "$@"\n', 0o700)
        worker_file(folder, "lynx-report", wrapper + ' report "$@"\n', 0o700)
        command = worker_file(folder, harness, wrapper + " run\n", 0o700)
        worker_settings(harness, request, folder, relay, flags)
        worker_file(folder, "launch.json", json.dumps({
            "harness": harness, "cli": cli, "flags": flags,
            "checkout": request["checkout"],
        }))
        # Claude/Codex receive the text as the initial prompt. OpenCode's TUI only
        # fills the input, so the local AppWorkers uses the existing submit detector.
        worker_file(folder, "prompt.txt", prompt)
        with contextlib.closing(sqlite3.connect(os.path.join(folder, "events.sqlite3"))) as database:
            database.execute("CREATE TABLE events(id INTEGER PRIMARY KEY AUTOINCREMENT, data TEXT NOT NULL)")
            database.execute("CREATE TABLE latest_hook(slot INTEGER PRIMARY KEY CHECK(slot=1), payload TEXT NOT NULL)")
        return {"run": os.path.basename(folder), "command": command}
    except BaseException:
        shutil.rmtree(folder)
        raise
    finally:
        os.umask(previous_umask)


def worker_poll(request):
    folder = worker_dir(request["run"])
    with open(os.path.join(folder, "launch.json"), encoding="utf-8") as launch:
        saved = json.load(launch)
    checkout = request["checkout"]
    if any(saved["checkout"][key] != checkout[key]
           for key in ("path", "gitCommonDir", "gitIdentity")):
        reject("The SSH worker belongs to a different worktree.")
    ack = request["ack"]
    if type(ack) is not int or ack < 0:
        reject("Invalid SSH worker event cursor.")
    deadline = time.monotonic() + 10
    with contextlib.closing(sqlite3.connect(os.path.join(folder, "events.sqlite3"), timeout=2)) as database:
        database.execute("DELETE FROM events WHERE id <= ?", (ack,))
        database.commit()
        while True:
            rows = database.execute(
                "SELECT id,data FROM events WHERE id > ? ORDER BY id LIMIT 32", (ack,)
            ).fetchall()
            events = [{"id": sequence, **json.loads(data)} for sequence, data in rows]
            latest = None
            if request["restore"] and not any(item["kind"] == "hook" for item in events):
                latest = database.execute("SELECT payload FROM latest_hook WHERE slot=1").fetchone()
            if events or latest is not None or time.monotonic() >= deadline:
                return {"events": events, "latestHook": json.loads(latest[0]) if latest else None}
            time.sleep(0.2)


def worker_remove(request):
    folder = worker_dir(request["run"])
    # An explicit close from the terminal manager already ended the worker's
    # process. Remove only the unique temporary bundle belonging to this run.
    shutil.rmtree(folder)
    return None


def worker_dispatch(request):
    operation = request["operation"]
    if operation == "workerCheck":
        bound_path(request["checkout"])
        worker_cli(request["harness"])
        return None
    if operation == "workerPrepare":
        return worker_prepare(request)
    if operation == "workerPoll":
        return worker_poll(request)
    if operation == "workerRemove":
        return worker_remove(request)
    if operation == "workerNewWorktree":
        root = bound_path(request["checkout"])
        name = request["name"]
        if not isinstance(name, str) or not WORKER_BRANCH.fullmatch(name):
            reject("Invalid worker branch.")
        return create_worktree(root, os.path.join(os.path.dirname(root), name), name)
    if operation == "workerSnapshot":
        return worker_snapshot(request)
    if operation == "workerLand":
        return worker_land(request)
    reject("Unknown SSH worker operation.")


def worker_digest(root, path):
    parts = relative(path)
    try:
        with directory(root, parts[:-1]) as folder:
            metadata = os.stat(parts[-1], dir_fd=folder, follow_symlinks=False)
            if stat.S_ISLNK(metadata.st_mode):
                # Compare the link itself, never its destination.
                target = os.readlink(parts[-1], dir_fd=folder)
                return {"Link": target.encode("utf-8", "replace").decode()}
            if not stat.S_ISREG(metadata.st_mode) or metadata.st_size > 262144:
                return {"Metadata": [metadata.st_size, max(0, metadata.st_mtime_ns)]}
            fd = os.open(parts[-1], os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=folder)
            with os.fdopen(fd, "rb") as stream:
                opened = os.fstat(stream.fileno())
                if not stat.S_ISREG(opened.st_mode) or identity(opened) != identity(metadata):
                    return "Unavailable"
                data = stream.read(262145)
                if len(data) > 262144:
                    return "Unavailable"
                return {"Content": hashlib.sha256(data).hexdigest()}
    except FileNotFoundError:
        return "Missing"
    except OSError:
        return "Unavailable"


WORKER_KINDS = {"A": "added", "M": "modified", "D": "deleted", "R": "renamed",
                "C": "copied", "T": "typeChanged"}


def worker_snapshot(request):
    root = bound_path(request["checkout"])
    watch = request["watch"]
    if not isinstance(watch, list) or len(watch) > 500:
        reject("Invalid worktree snapshot paths.")
    for path in watch:
        relative(path)
    watch = set(watch)
    head = git_line(root, ["rev-parse", "--verify", "-q", "HEAD"], ok=(0, 1)) or None
    entries = git_status(root)
    states = {}
    truncated = False
    # Watch before new edits so the fixed-size snapshot never forgets the
    # beginning of the turn simply because many new changes later appeared.
    for entry in sorted(entries, key=lambda item: (item["path"] not in watch, item["path"])):
        path = entry["path"]
        watch.discard(path)
        if len(states) + len(watch) >= 500:
            truncated = True
            continue
        index, worktree = entry["indexStatus"], entry["worktreeStatus"]
        if index == "!" or worktree == "!":
            continue
        staged, unstaged = WORKER_KINDS.get(index), WORKER_KINDS.get(worktree)
        if index == "?" and worktree == "?":
            staged, unstaged = None, "untracked"
        if "U" in (index, worktree) or (index == worktree and index in ("A", "D")):
            staged, unstaged = None, "conflicted"
        states[path] = {"staged": staged, "unstaged": unstaged,
                        "original_path": entry["originalPath"],
                        "digest": "Missing" if "deleted" in (staged, unstaged) else worker_digest(root, path)}
    for path in watch:
        parts = relative(path)
        try:
            with directory(root, parts[:-1]) as folder:
                os.stat(parts[-1], dir_fd=folder, follow_symlinks=False)
        except FileNotFoundError:
            states[path] = {"staged": None, "unstaged": None, "original_path": None, "digest": "Missing"}
        except OSError:
            # A changed symlink or inaccessible directory is not evidence
            # that a watched file was removed.
            truncated = True
    committed = []
    if request["ending"] and head and head != request.get("before"):
        before = request.get("before")
        if before and not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", before):
            reject("Invalid starting commit in SSH worktree snapshot.")
        args = (["diff", "--name-only", "--no-renames", "--no-ext-diff", "--no-textconv", "-z", before, head]
                if before else ["log", "--format=", "--name-only", "--no-renames", "-z", head])
        committed = sorted({name.decode("utf-8") for name in git_run(root, args).split(b"\0") if name})
    return {"snapshot": {"head": head, "states": states, "truncated": truncated},
            "committed": committed[:2000], "committedTruncated": len(committed) > 2000}


def worker_land(request):
    source = request["checkout"]
    target = request["target"]
    source_path, target_path = bound_path(source), bound_path(target)
    if (source["gitIdentity"] != target["gitIdentity"] or
            source["gitCommonDir"] != target["gitCommonDir"] or source_path == target_path):
        reject("Landing requires distinct worktrees in the same checkout on the same SSH host.")
    for root in (source_path, target_path):
        if git_status(root):
            reject("Both worktrees must be clean before landing.")
        for kind in ("MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-apply", "rebase-merge"):
            marker = git_line(root, ["rev-parse", "--path-format=absolute", "--git-path", kind])
            if os.path.lexists(marker):
                reject("Finish the existing Git operation before landing.")
    branch = git_line(source_path, ["symbolic-ref", "--quiet", "--short", "HEAD"], ok=(0, 1))
    if not branch:
        reject("The worker is not on a branch.")
    commit = git_line(source_path, ["rev-parse", "--verify", "HEAD"])
    if not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", commit):
        reject("Invalid worker commit.")
    if git_run(target_path, ["config", "--name-only", "--get-regexp", r"^merge\..*\.driver$"], ok=(0, 1)):
        reject("This worktree has a custom merge driver. Land the worker from its SSH terminal.")
    overrides = (*no_filters(target_path), "-c", "merge.autoStash=false")
    try:
        git_run(target_path, ["merge", "--no-ff", "--no-edit", "--", commit], overrides=overrides)
    except WorkspaceError:
        # Only undo the merge Git just attempted. Never reset the worktree.
        git_run(target_path, ["merge", "--abort"], overrides=overrides, ok=(0, 128))
        raise
    return "merged " + branch
