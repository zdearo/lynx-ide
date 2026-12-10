"""Fixed, one-shot remote workspace protocol. stdin is data, never shell input."""

import contextlib
import errno
import fcntl
import hashlib
import json
import os
import re
import secrets
import selectors
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time

TEXT_LIMIT = 2 * 1024 * 1024
WIRE_LIMIT = 16 * 1024 * 1024
GIT_LIMIT = 2 * 1024 * 1024
DIR_LIMIT = 5000
OPEN_DIR = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
TEMP_PREFIX = ".lynx-remote-save-"
CONFLICT = "File changed on the remote host. Reload it before saving."


class WorkspaceError(Exception):
    pass


def reject(message):
    raise WorkspaceError(message)


def absolute(value):
    if not isinstance(value, str) or not value.startswith("/") or value.startswith("//"):
        reject("Choose an absolute path on the remote host.")
    if "\0" in value or len(value.encode("utf-8")) > 4096:
        reject("Invalid remote path.")
    return value


def relative(value, allow_root=False):
    if allow_root and value == "":
        return []
    if not isinstance(value, str) or len(value.encode("utf-8")) > 4096 or "\0" in value:
        reject("Invalid relative path.")
    parts = value.split("/")
    if any(part in ("", ".", "..", ".git") or part.startswith(TEMP_PREFIX) for part in parts):
        reject("Path must stay inside the remote worktree, outside Git metadata.")
    return parts


def git_environment():
    env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    env.update(
        LC_ALL="C",
        GIT_CONFIG_NOSYSTEM="1",
        GIT_CONFIG_GLOBAL=os.devnull,
        GIT_TERMINAL_PROMPT="0",
        GIT_NO_LAZY_FETCH="1",
    )
    return env


def git_run(path, args, *, overrides=(), ok=(0,), timeout=12, input_data=None, literal=True):
    command = [
        "git",
        "--no-pager",
        "--no-optional-locks",
        *(["--literal-pathspecs"] if literal else []),
        "-c", "core.fsmonitor=false",
        "-c", "core.untrackedCache=false",
        "-c", "core.hooksPath=" + os.devnull,
        "-c", "protocol.allow=never",
        *overrides,
        "-C", path,
        *args,
    ]
    with contextlib.ExitStack() as resources:
        stdin = subprocess.DEVNULL
        if input_data is not None:
            stdin = resources.enter_context(tempfile.TemporaryFile())
            stdin.write(input_data)
            stdin.seek(0)
        child = resources.enter_context(subprocess.Popen(
            command,
            stdin=stdin,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=git_environment(),
            start_new_session=True,
        ))
        selector = resources.enter_context(selectors.DefaultSelector())
        stdout, stderr = bytearray(), bytearray()
        selector.register(child.stdout, selectors.EVENT_READ, (stdout, GIT_LIMIT))
        selector.register(child.stderr, selectors.EVENT_READ, (stderr, 16 * 1024))
        deadline = time.monotonic() + timeout
        try:
            while selector.get_map():
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    reject("Remote Git command timed out.")
                for key, _ in selector.select(remaining):
                    data = os.read(key.fd, 65536)
                    if not data:
                        selector.unregister(key.fileobj)
                        continue
                    buffer, limit = key.data
                    if len(buffer) + len(data) > limit:
                        reject("Remote Git output exceeded the preview limit.")
                    buffer.extend(data)
            status = child.wait(timeout=max(0.001, deadline - time.monotonic()))
        except (WorkspaceError, subprocess.TimeoutExpired) as error:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(child.pid, signal.SIGKILL)
            if isinstance(error, WorkspaceError):
                raise
            reject("Remote Git command timed out.")
    if status not in ok:
        message = bytes(stderr).decode("utf-8", "replace").strip()[:800]
        reject(message or "Remote Git command failed.")
    return bytes(stdout)


def git_line(path, args, ok=(0,)):
    return git_run(path, args, ok=ok).removesuffix(b"\n").decode("utf-8")


def no_filters(path):
    # Read operations and initial checkout should not execute configured helpers
    # (including LFS filters), arbitrary external diff, hooks, or fsmonitor.
    configured = git_run(
        path,
        ["config", "--null", "--name-only", "--get-regexp",
         r"^filter\..*\.(clean|smudge|process|required)$"],
        ok=(0, 1),
    ).split(b"\0")
    keys = sorted({key.decode("utf-8") for key in configured if key})
    if len(keys) > 128 or sum(len(key) for key in keys) > 8192:
        reject("This remote worktree has too many Git filter settings.")
    overrides = []
    for key in keys:
        overrides.extend(("-c", key + ("=false" if key.endswith(".required") else "=")))
    return overrides


def git_identity(common):
    metadata = os.stat(common, follow_symlinks=False)
    if not stat.S_ISDIR(metadata.st_mode):
        reject("The Git common directory is no longer a directory.")
    return f"{metadata.st_dev}:{metadata.st_ino}"


def inspect_checkout(path):
    chosen = os.path.realpath(absolute(path))
    if not os.path.isdir(chosen):
        reject("That checkout directory does not exist on this host.")
    top = git_line(chosen, ["rev-parse", "--show-toplevel"])
    if top != chosen:
        reject("Choose the root of a Git checkout, not a subdirectory.")
    common = os.path.realpath(absolute(git_line(
        chosen, ["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )))
    return {
        "path": chosen,
        "gitCommonDir": common,
        "gitIdentity": git_identity(common),
        "branch": git_line(chosen, ["symbolic-ref", "--quiet", "--short", "HEAD"], ok=(0, 1)) or None,
        "head": git_line(chosen, ["rev-parse", "--verify", "--quiet", "HEAD"], ok=(0, 1)),
    }


def bound_path(checkout):
    # Validate every request on the host. A checkout removed/replaced by another
    # project must not silently inherit the old remote binding.
    path = absolute(checkout["path"])
    common = absolute(checkout["gitCommonDir"])
    if os.path.realpath(path) != path or os.path.realpath(common) != common:
        reject("The registered remote checkout path changed.")
    top = git_line(path, ["rev-parse", "--show-toplevel"])
    actual = git_line(path, ["rev-parse", "--path-format=absolute", "--git-common-dir"])
    if (top != path or os.path.realpath(absolute(actual)) != common
            or git_identity(common) != checkout["gitIdentity"]):
        reject("This worktree no longer belongs to the registered remote checkout.")
    return path


@contextlib.contextmanager
def directory(root, parts):
    # Open each path component relative to the already-open parent. A symlink
    # swapped in concurrently cannot redirect a read/write to an outside path.
    parent = os.open("/", OPEN_DIR)
    try:
        components = [part for part in root.split("/") if part] + parts
        for part in components:
            child = os.open(part, OPEN_DIR, dir_fd=parent)
            os.close(parent)
            parent = child
        yield parent
    finally:
        os.close(parent)


def list_directory(root, path):
    parts = relative(path, allow_root=True)
    entries = []
    with directory(root, parts) as folder, os.scandir(folder) as children:
        for entry in children:
            if entry.name == ".git" or entry.name.startswith(TEMP_PREFIX):
                continue
            name = entry.name
            try:
                name.encode("utf-8")
            except UnicodeError:
                continue
            if entry.is_symlink():
                kind = "symlink"
            elif entry.is_dir(follow_symlinks=False):
                kind = "directory"
            elif entry.is_file(follow_symlinks=False):
                kind = "file"
            else:
                continue
            if len(entries) >= DIR_LIMIT:
                reject("This remote folder has too many entries to preview.")
            entries.append({"name": name, "path": "/".join(parts + [name]), "kind": kind})
    entries.sort(key=lambda item: (item["kind"] != "directory", item["name"].casefold(), item["name"]))
    return entries


def file_bytes(parent, name):
    descriptor = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=parent)
    with os.fdopen(descriptor, "rb") as file:
        before = os.fstat(file.fileno())
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1:
            reject("Only regular files without additional links can be edited remotely.")
        if before.st_size > TEXT_LIMIT:
            reject("This remote file exceeds the 2 MiB text limit.")
        data = file.read(TEXT_LIMIT + 1)
        if len(data) > TEXT_LIMIT:
            reject("This remote file exceeds the 2 MiB text limit.")
        after = os.fstat(file.fileno())
        if identity(before) != identity(after):
            reject(CONFLICT)
        if b"\0" in data:
            reject("This remote file is not UTF-8 text.")
        return data, after


def identity(metadata):
    return (
        metadata.st_dev, metadata.st_ino, metadata.st_mode,
        metadata.st_size, metadata.st_mtime_ns, metadata.st_ctime_ns,
    )


def document(path, data):
    try:
        content = data.decode("utf-8")
    except UnicodeError:
        reject("This remote file is not UTF-8 text.")
    return {"path": path, "content": content, "revision": hashlib.sha256(data).hexdigest()}


def read_file(root, path):
    parts = relative(path)
    with directory(root, parts[:-1]) as folder:
        data, _ = file_bytes(folder, parts[-1])
    return document(path, data)


def save_file(root, path, expected_revision, content):
    parts = relative(path)
    if not isinstance(content, str):
        reject("Invalid remote file content.")
    data = content.encode("utf-8")
    if len(data) > TEXT_LIMIT:
        reject("This remote file exceeds the 2 MiB text limit.")
    if b"\0" in data:
        reject("Remote text files cannot contain NUL bytes.")
    if not isinstance(expected_revision, str) or not re.fullmatch("[0-9a-f]{64}", expected_revision):
        reject("Read this remote file before saving it.")
    name = parts[-1]
    with directory(root, parts[:-1]) as folder:
        # Coordinate concurrent Lynx writes without locking an inode that is
        # about to be replaced. Non-Lynx writers are checked before replacement.
        try:
            fcntl.flock(folder, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            reject("Another remote save is in progress here. Try again.")
        original, original_stat = file_bytes(folder, name)
        if document(path, original)["revision"] != expected_revision:
            reject(CONFLICT)
        if data == original:
            return document(path, data)
        temporary = TEMP_PREFIX + secrets.token_hex(16)
        descriptor = os.open(
            temporary,
            os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
            0o600,
            dir_fd=folder,
        )
        try:
            with os.fdopen(descriptor, "wb") as file:
                os.fchmod(file.fileno(), original_stat.st_mode & 0o777)
                file.write(data)
                file.flush()
                os.fsync(file.fileno())
            # Verify both contents and identity as close to replacement as possible.
            latest, latest_stat = file_bytes(folder, name)
            if (latest != original or identity(latest_stat) != identity(original_stat)
                    or identity(os.stat(name, dir_fd=folder, follow_symlinks=False)) != identity(original_stat)):
                reject(CONFLICT)
            with directory(root, parts[:-1]) as current_folder:
                opened = os.fstat(folder)
                current = os.fstat(current_folder)
                if (current.st_dev, current.st_ino) != (opened.st_dev, opened.st_ino):
                    reject(CONFLICT)
            os.replace(temporary, name, src_dir_fd=folder, dst_dir_fd=folder)
            # The operation has committed at this point. Ambiguous post-rename
            # fsync failures must not report a failed save and invite a retry.
            with contextlib.suppress(OSError):
                os.fsync(folder)
        finally:
            with contextlib.suppress(FileNotFoundError):
                os.unlink(temporary, dir_fd=folder)
    return document(path, data)


def git_status(root):
    raw = git_run(
        root, ["status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignore-submodules=all"],
        overrides=no_filters(root),
    ).split(b"\0")
    entries = []
    offset = 0
    while offset < len(raw) and raw[offset]:
        entry = raw[offset]
        offset += 1
        if len(entry) < 4 or entry[2:3] != b" ":
            reject("Remote Git returned an invalid status entry.")
        index, worktree = chr(entry[0]), chr(entry[1])
        old_path = None
        if index in ("R", "C") or worktree in ("R", "C"):
            if offset == len(raw) or not raw[offset]:
                reject("Remote Git returned an invalid rename.")
            old_path = raw[offset].decode("utf-8")
            offset += 1
        entries.append({
            "path": entry[3:].decode("utf-8"),
            "originalPath": old_path,
            "indexStatus": index,
            "worktreeStatus": worktree,
        })
    return entries


def git_diff(root, request):
    args = ["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--ignore-submodules=all"]
    if request["staged"]:
        args.append("--cached")
    args.append("--")
    path = request.get("path")
    if path is not None:
        relative(path)
        args.append(path)
    return git_run(root, args, overrides=no_filters(root)).decode("utf-8", "replace")


def list_worktrees(root):
    raw = git_run(root, ["worktree", "list", "--porcelain", "-z"])
    entries = []
    for chunk in raw.split(b"\0\0"):
        if not chunk:
            continue
        fields = dict(field.decode("utf-8").partition(" ")[::2] for field in chunk.split(b"\0") if field)
        path = fields.get("worktree")
        if path is None:
            reject("Remote Git returned an invalid worktree entry.")
        branch = fields.get("branch")
        entries.append({
            "path": path,
            "head": fields.get("HEAD", ""),
            "branch": branch.removeprefix("refs/heads/") if branch else None,
            "bare": "bare" in fields,
            "locked": "locked" in fields,
            "prunable": "prunable" in fields,
        })
    return entries


def create_worktree(root, path, branch):
    path = os.path.normpath(absolute(path))
    if not isinstance(branch, str) or not branch or branch.startswith(("-", "@{")) or len(branch.encode("utf-8")) > 256:
        reject("Choose a valid new Git branch name.")
    if git_line(root, ["check-ref-format", "--branch", branch]) != branch:
        reject("Choose a valid new Git branch name.")
    parent, name = os.path.split(path)
    parent = os.path.realpath(parent)
    target = os.path.join(parent, name)
    if not name or not os.path.isdir(parent) or os.path.lexists(target):
        reject("Choose a new directory inside an existing remote folder.")
    if ".git" in target.split("/") or os.path.commonpath((root, target)) == root:
        reject("Create remote worktrees outside the currently selected worktree.")
    git_run(
        root, ["worktree", "add", "-b", branch, "--", target, "HEAD"],
        overrides=no_filters(root), timeout=30,
    )
    return inspect_checkout(target)


def terminal(request):
    path = bound_path(request["checkout"])
    session = request["session"]
    if not isinstance(session, str) or not re.fullmatch(r"lynx-[A-Za-z0-9_-]{1,80}", session):
        reject("Invalid remote session identifier.")
    tmux = shutil.which("tmux")
    if not tmux:
        reject("Install tmux on this host to use the remote terminal.")
    with directory(path, []) as folder:
        os.fchdir(folder)
    # A dedicated server leaves the user's tmux server and config untouched.
    # In particular, destroy-unattached would defeat SSH reconnects. Without
    # -c, tmux uses the client's cwd and never interprets the path as a format.
    os.execv(tmux, [tmux, "-L", "lynx-ide", "-f", os.devnull, "new-session", "-A", "-s", session])


def canvas_terminal(checkout):
    import pwd
    path = bound_path(checkout)
    # Use the SSH account's shell, never a local user setting or a shell string
    # from the renderer. Keep the validated directory open until fchdir.
    shell = pwd.getpwuid(os.getuid()).pw_shell or "/bin/sh"
    if not os.path.isabs(shell) or not os.path.isfile(shell) or not os.access(shell, os.X_OK):
        reject("The SSH account does not have an executable login shell.")
    with directory(path, []) as folder:
        os.fchdir(folder)
    os.execv(shell, ["-" + os.path.basename(shell), "-i"])


def dispatch(request):
    operation = request["operation"]
    if operation == "inspectCheckout":
        return inspect_checkout(request["path"])
    # The transport supplies this extension only for the bootstrap commands.
    extension = globals().get("bootstrap_dispatch")
    if extension is not None and operation in ("bootstrapWorktree", "cloneProject"):
        return extension(request)
    extension = globals().get("ui_dispatch")
    if extension is not None and operation == "worktreeUi":
        return extension(request)
    root = bound_path(request["checkout"])
    if operation == "listDirectory":
        return list_directory(root, request["path"])
    if operation == "readFile":
        return read_file(root, request["path"])
    if operation == "saveFile":
        return save_file(root, request["path"], request["expectedRevision"], request["content"])
    if operation == "gitStatus":
        return git_status(root)
    if operation == "gitDiff":
        return git_diff(root, request)
    if operation == "listWorktrees":
        return list_worktrees(root)
    if operation == "createWorktree":
        return create_worktree(root, request["path"], request["branch"])
    reject("Unknown remote workspace operation.")


def main():
    interactive = len(sys.argv) == 3 and sys.argv[1] in ("--terminal", "--canvas-terminal")
    try:
        if interactive:
            data = json.loads(sys.argv[2])
            if sys.argv[1] == "--canvas-terminal":
                canvas_terminal(data)
            else:
                terminal(data)
            return
        raw = sys.stdin.buffer.read(WIRE_LIMIT + 1)
        if len(raw) > WIRE_LIMIT:
            reject("The remote workspace request exceeded its size limit.")
        result = dispatch(json.loads(raw))
        payload = json.dumps({"result": result}, separators=(",", ":")).encode("ascii")
        if len(payload) > WIRE_LIMIT:
            reject("The remote workspace response exceeded its size limit.")
    except (WorkspaceError, ValueError, OSError, KeyError, TypeError) as error:
        if isinstance(error, OSError) and error.errno in (errno.ELOOP, errno.ENOTDIR):
            message = "Remote symlinks cannot be opened or traversed."
        elif isinstance(error, UnicodeError):
            message = "This remote path cannot be represented as UTF-8."
        else:
            message = str(error)[:1000]
        if interactive:
            print(message, file=sys.stderr)
            sys.exit(1)
        payload = json.dumps({"error": message}, separators=(",", ":")).encode("ascii")
    sys.stdout.buffer.write(payload)


if __name__ == "__main__":
    main()
