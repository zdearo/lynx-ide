"""Shared checkout binding for the existing terminal and worker transports."""

import contextlib
import errno
import json
import os
import selectors
import signal
import stat
import subprocess
import sys
import tempfile
import time

WIRE_LIMIT = 16 * 1024 * 1024
GIT_LIMIT = 2 * 1024 * 1024
OPEN_DIR = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
TEMP_PREFIX = ".lynx-remote-save-"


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


def host_git_environment():
    # Honor this host's own Git identity, hooks, signing, credential helpers and gh login.
    # Don't allow an SSH environment variable to redirect the repository or enable debug output.
    stripped = {"GH_REPO", "GH_HOST", "GH_DEBUG", "GH_FORCE_TTY", "GH_PAGER", "PAGER",
                "SSLKEYLOGFILE", "GCM_TRACE", "GCM_TRACE_SECRETS"}
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_") and k not in stripped}
    env.update(LC_ALL="C", GIT_TERMINAL_PROMPT="0", GIT_NO_LAZY_FETCH="1",
               GIT_EDITOR="true", GIT_SEQUENCE_EDITOR="true", GH_PROMPT_DISABLED="1",
               GH_NO_UPDATE_NOTIFIER="1", GH_NO_EXTENSION_UPDATE_NOTIFIER="1", NO_COLOR="1")
    return env


def git_run(path, args, *, overrides=(), ok=(0,), timeout=12, input_data=None, literal=True,
            host_identity=False):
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
            env=host_git_environment() if host_identity else git_environment(),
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



def identity(metadata):
    return (
        metadata.st_dev, metadata.st_ino, metadata.st_mode,
        metadata.st_size, metadata.st_mtime_ns, metadata.st_ctime_ns,
    )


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




def dispatch(request):
    operation = request["operation"]
    if operation == "persistentTerminal":
        return persistent_terminal_wire(request)
    if operation.startswith("worker"):
        return worker_dispatch(request)
    reject("Unknown remote operation.")


def main():
    try:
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
        payload = json.dumps({"error": message}, separators=(",", ":")).encode("ascii")
    sys.stdout.buffer.write(payload)


if __name__ == "__main__":
    main()
