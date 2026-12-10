"""Existing worktree UI operations, kept in the registered checkout on the SSH host."""
import base64

REMOTE_IMAGE_LIMIT = 10 * 1024 * 1024
IMAGE_MIMES = {
    "png": "image/png", "jpg": "image/jpeg", "jpeg": "image/jpeg", "gif": "image/gif",
    "webp": "image/webp", "avif": "image/avif", "bmp": "image/bmp", "ico": "image/x-icon",
}


class UiError(Exception):
    def __init__(self, kind, message):
        super().__init__(message)
        self.kind = kind


def scope_parts(path, allow_root=False):
    parts = relative(path, allow_root=allow_root)
    if any(part.casefold() == ".git" or "\\" in part for part in parts):
        raise UiError("invalidPath", "Choose a path inside this remote worktree.")
    return parts


def check_reference(path, parts, allow_missing=False):
    try:
        with directory(path, parts[:-1]) as fd:
            return os.stat(parts[-1], dir_fd=fd, follow_symlinks=False)
    except FileNotFoundError:
        if allow_missing:
            return None
        raise


def regular_bytes(root, path, limit):
    parts = scope_parts(path)
    with directory(root, parts[:-1]) as fd:
        leaf = os.open(parts[-1], os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW, dir_fd=fd)
        with os.fdopen(leaf, "rb") as file:
            st = os.fstat(file.fileno())
            if not stat.S_ISREG(st.st_mode) or st.st_nlink != 1:
                raise UiError("notAFile", "Only regular files without additional links are supported.")
            if st.st_size > limit:
                raise UiError("fileTooLarge", "This remote file is too large to open in Lynx.")
            content = file.read(limit + 1)
            if len(content) > limit:
                raise UiError("fileTooLarge", "This remote file is too large to open in Lynx.")
            return content


def as_text(content):
    if b"\0" in content:
        raise UiError("binaryFile", "This remote file is not UTF-8 text.")
    try:
        return content.decode("utf-8")
    except UnicodeError:
        raise UiError("binaryFile", "This remote file is not UTF-8 text.") from None


def directory_ui(root, path):
    parts = scope_parts(path, True)
    entries = []
    truncated = False
    with directory(root, parts) as fd, os.scandir(fd) as listing:
        for item in listing:
            if item.name.casefold() == ".git" or item.name.startswith(TEMP_PREFIX):
                continue
            try:
                item.name.encode("utf-8")
            except UnicodeError:
                continue
            # Never dereference a symlink to decide what it is.
            folder = item.is_dir(follow_symlinks=False)
            if len(entries) >= DIR_LIMIT:
                truncated = True
                break
            entries.append({
                "name": item.name, "kind": "directory" if folder else "file",
                "symlink": item.is_symlink(), "ignored": False,
            })
    entries.sort(key=lambda entry: (entry["kind"] != "directory", entry["name"].casefold(), entry["name"]))
    if entries:
        prefix = path + "/" if path else ""
        ask = [prefix + row["name"] + ("/" if row["kind"] == "directory" else "") for row in entries]
        ignored = set(git_run(root, ["check-ignore", "-z", "--stdin"], ok=(0, 1, 128), literal=False,
                              input_data=("\0".join(ask) + "\0").encode("utf-8")).decode("utf-8").split("\0"))
        # Tracked files and directories containing tracked files still show up.
        tracked_dirs = set()
        if any(item in ignored and item.endswith("/") for item in ask):
            for tracked in git_run(root, ["ls-files", "-z", "--cached", "--", path or "."]).decode("utf-8").split("\0"):
                if tracked.startswith(prefix) and "/" in tracked[len(prefix):]:
                    tracked_dirs.add(prefix + tracked[len(prefix):].split("/", 1)[0] + "/")
        for item, entry in zip(ask, entries):
            entry["ignored"] = item in ignored and item not in tracked_dirs
    return {"entries": entries, "truncated": truncated}


def search_ui(root, args):
    path = args["directory"]
    with directory(root, scope_parts(path, True)):
        pass
    asked = [
        (["--cached", "--others", "--exclude-standard"], False),
    ]
    if args["includeIgnored"]:
        asked.append((["--others", "--ignored", "--exclude-standard"], True))
    result = {}
    query = args["query"].casefold().strip()
    for flags, ignored in asked:
        found = git_run(root, ["ls-files", "-z", *flags, "--", path or "."]).decode("utf-8").split("\0")
        for candidate in found:
            if not candidate or query not in candidate.casefold() or candidate in result:
                continue
            parts = scope_parts(candidate)
            if not args["includeHidden"] and any(part.startswith(".") for part in parts):
                continue
            try:
                entry = check_reference(root, parts)
            except OSError:
                continue
            if stat.S_ISREG(entry.st_mode):
                result[candidate] = ignored
            if len(result) >= 250:
                break
        if len(result) >= 250:
            break
    return [{"path": path, "ignored": result[path]} for path in sorted(result)]


def safe_name(value):
    parts = scope_parts(value)
    if (len(parts) != 1 or value.startswith(" ") or value.endswith((" ", "."))
            or any(ord(ch) < 32 or ch in ':<>|"?*' for ch in value)
            or re.fullmatch(r"(?i)(con|prn|aux|nul|com[1-9]|lpt[1-9])", value.split(".")[0])):
        raise UiError("invalidName", "Choose a single file or folder name.")
    return value


def create_ui(root, args):
    parts = scope_parts(args["directory"], True)
    leaf = safe_name(args["name"])
    with directory(root, parts) as fd:
        if args["folder"]:
            os.mkdir(leaf, dir_fd=fd)
        else:
            os.close(os.open(leaf, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o666, dir_fd=fd))
    return "/".join([*parts, leaf])


def rename_ui(root, args):
    parts = scope_parts(args["path"])
    name = safe_name(args["name"])
    if name == parts[-1]:
        raise UiError("invalidName", "Choose a different name.")
    with directory(root, parts[:-1]) as fd:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        before = os.stat(parts[-1], dir_fd=fd, follow_symlinks=False)
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1:
            raise UiError("notAFile", "Only regular files without additional links can be renamed.")
        # Unlike POSIX rename(), link fails if the destination already exists.
        os.link(parts[-1], name, src_dir_fd=fd, dst_dir_fd=fd, follow_symlinks=False)
        try:
            source = os.stat(parts[-1], dir_fd=fd, follow_symlinks=False)
            dest = os.stat(name, dir_fd=fd, follow_symlinks=False)
            if ((dest.st_ino, dest.st_dev) != (before.st_ino, before.st_dev)
                    or identity(source) != identity(dest)):
                raise UiError("fileChanged", CONFLICT)
            os.unlink(parts[-1], dir_fd=fd)
        except (OSError, UiError):
            with contextlib.suppress(OSError):
                dest = os.stat(name, dir_fd=fd, follow_symlinks=False)
                if (dest.st_ino, dest.st_dev) == (before.st_ino, before.st_dev):
                    os.unlink(name, dir_fd=fd)
            raise
    return "/".join([*parts[:-1], name])


def delete_ui(root, path):
    parts = scope_parts(path)
    with directory(root, parts[:-1]) as fd:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        entry = os.stat(parts[-1], dir_fd=fd, follow_symlinks=False)
        if not stat.S_ISREG(entry.st_mode) or entry.st_nlink != 1:
            raise UiError("notAFile", "Only regular files without additional links can be deleted.")
        os.unlink(parts[-1], dir_fd=fd)


def git_snapshot(root):
    opts = no_filters(root)
    def diff_count(staged):
        try:
            return git_run(root, ["diff", "--numstat", "-z", "--no-ext-diff", "--no-textconv",
                                  "--ignore-submodules=all", *(["--cached"] if staged else []), "--"],
                           overrides=opts).decode("utf-8", "replace")
        except WorkspaceError:
            # Count limits must not hide an otherwise usable status list.
            return ""
    return {
        "status": git_run(root, ["status", "--porcelain=v1", "-z", "--untracked-files=all",
                                 "--ignore-submodules=all"], overrides=opts).decode("utf-8", "replace"),
        "head": git_line(root, ["rev-parse", "--verify", "--quiet", "HEAD"], ok=(0, 1)) or None,
        "stagedCounts": diff_count(True),
        "unstagedCounts": diff_count(False),
    }


def current_text(root, path):
    try:
        return as_text(regular_bytes(root, path, TEXT_LIMIT))
    except FileNotFoundError:
        return None


def stored_text(root, revision, path):
    spec = f"{revision}:{path}"
    object_id = git_line(root, ["rev-parse", "--verify", "--quiet", spec], ok=(0, 1))
    if not object_id:
        return None
    if not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", object_id):
        raise UiError("git", "Git returned an invalid object identifier.")
    size = int(git_line(root, ["cat-file", "-s", object_id]))
    if size > TEXT_LIMIT:
        raise UiError("fileTooLarge", "This version is too large to show as text.")
    return as_text(git_run(root, ["cat-file", "blob", object_id]))


def base_revision(root):
    target = git_line(root, ["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"], ok=(0, 1))
    if not target:
        candidates = [f"refs/remotes/origin/{ref}" for ref in ("main", "master")]
        target = next((ref for ref in candidates if git_line(
            root, ["rev-parse", "--verify", "--quiet", ref], ok=(0, 1))), "")
    if not target or not target.startswith("refs/remotes/origin/"):
        raise UiError("changeRefused", "No known origin default branch is available on this host.")
    return git_line(root, ["merge-base", "HEAD", target])


def commit_hash(value):
    if not isinstance(value, str) or not re.fullmatch(r"[0-9a-fA-F]{7,64}", value):
        raise UiError("changeRefused", "Choose a valid commit hash.")
    return value


def diff_ui(root, args):
    path, old, source = args["path"], args.get("originalPath") or args["path"], args["source"]
    scope_parts(path)
    scope_parts(old)
    kind = source["kind"]
    if kind == "head":
        original, modified = stored_text(root, "HEAD", old), current_text(root, path)
    elif kind == "staged":
        original, modified = stored_text(root, "HEAD", old), stored_text(root, "", path)
    elif kind == "unstaged":
        original, modified = stored_text(root, "", old), current_text(root, path)
    elif kind == "base":
        original, modified = stored_text(root, base_revision(root), old), current_text(root, path)
    elif kind == "commit":
        commit = commit_hash(source["hash"])
        original, modified = stored_text(root, commit + "^", old), stored_text(root, commit, path)
    else:
        raise UiError("changeRefused", "Choose a valid Git diff source.")
    return {"original": original, "modified": modified}


def stage_ui(root, args, undo):
    paths = args["paths"]
    if not isinstance(paths, list) or len(paths) > 5000:
        raise UiError("changeRefused", "Select no more than 5,000 file paths at a time.")
    for path in paths:
        parts = scope_parts(path)
        entry = check_reference(root, parts, allow_missing=True)
        if entry is not None and stat.S_ISDIR(entry.st_mode):
            raise UiError("changeRefused", "Stage only individual files, not directories.")
    for offset in range(0, len(paths), 100):
        command = ["reset", "-q", "--"] if undo else ["add", "-A", "--"]
        git_run(root, [*command, *paths[offset:offset + 100]], overrides=no_filters(root))


def branches_ui(root):
    branch = git_line(root, ["symbolic-ref", "--quiet", "--short", "HEAD"], ok=(0, 1)) or None
    # Network operations aren't exposed here; don't advertise a push target.
    return {"branch": branch, "upstream": None, "ahead": 0, "behind": 0, "remote": None, "rewritten": False}


def history_ui(root, limit):
    limit = max(1, min(200, limit))
    data = git_run(root, ["log", f"--max-count={limit}", "-z", "--format=%H%x00%h%x00%an%x00%at%x00%s"], ok=(0, 128))
    fields = data.decode("utf-8", "replace").split("\0")
    unpushed = set(git_run(root, ["rev-list", "--max-count=500", "HEAD", "--not", "--remotes"],
                           ok=(0, 128)).decode("ascii").splitlines())
    commits = []
    for idx in range(0, len(fields) - 4, 5):
        full, short, author, epoch, subject = fields[idx:idx + 5]
        pushed = full not in unpushed
        commits.append({"hash": full, "shortHash": short, "author": author, "subject": subject,
                        "timestamp": max(0, min(4294967295, int(epoch))), "pushed": pushed})
    return commits


def commit_files_ui(root, value):
    value = commit_hash(value)
    raw = git_run(root, ["show", "--format=", "--first-parent", "-M", "-z", "--name-status", value, "--"])
    fields = iter(part for part in raw.decode("utf-8", "replace").split("\0") if part)
    kinds = {"A": "added", "D": "deleted", "M": "modified", "T": "typeChanged", "R": "renamed", "C": "copied"}
    files = []
    for status in fields:
        kind = kinds.get(status[0])
        path = next(fields, "")
        old = None
        if kind in ("renamed", "copied"):
            old, path = path, next(fields, "")
        if kind and path:
            files.append({"path": path, "originalPath": old, "kind": kind, "lines": None})
    return files


def ui_operation(root, name, args):
    if name == "directory":
        return directory_ui(root, args["path"])
    if name == "search":
        return search_ui(root, args)
    if name == "read":
        data = regular_bytes(root, args["path"], TEXT_LIMIT)
        return {"content": as_text(data), "hash": hashlib.sha256(data).hexdigest()}
    if name == "write":
        scope_parts(args["path"])
        revision = args.get("expectedHash")
        if revision is None:
            # Explicit overwrite in the normal editor still checks for a second concurrent write.
            revision = read_file(root, args["path"])["revision"]
        file = save_file(root, args["path"], revision, args["content"])
        return {"content": file["content"], "hash": file["revision"]}
    if name == "image":
        filename = args["path"]
        mime = IMAGE_MIMES.get(filename.rsplit(".", 1)[-1].lower())
        if not mime:
            raise UiError("binaryFile", "This is not a supported remote image.")
        data = regular_bytes(root, filename, REMOTE_IMAGE_LIMIT)
        return {"mime": mime, "data": base64.b64encode(data).decode("ascii")}
    if name == "create":
        return create_ui(root, args)
    if name == "rename":
        return rename_ui(root, args)
    if name == "delete":
        return delete_ui(root, args["path"])
    if name == "status":
        return git_snapshot(root)
    if name == "diff":
        return diff_ui(root, args)
    if name in ("stage", "unstage"):
        return stage_ui(root, args, name == "unstage")
    if name == "branch":
        return branches_ui(root)
    if name == "history":
        return history_ui(root, args["limit"])
    if name == "commitFiles":
        return commit_files_ui(root, args["hash"])
    raise UiError("changeRefused", "This operation is not supported for an SSH worktree.")


def ui_dispatch(request):
    try:
        root = bound_path(request["checkout"])
        return {"data": ui_operation(root, request["action"], request["args"])}
    except (WorkspaceError, UiError, OSError, UnicodeError, ValueError) as error:
        text = str(error)
        if isinstance(error, UiError):
            kind = error.kind
        elif isinstance(error, FileNotFoundError):
            kind = "pathNotFound"
            text = "This file or folder no longer exists on the SSH host."
        elif isinstance(error, FileExistsError):
            kind = "alreadyExists"
            text = "A file or folder with that name already exists on the SSH host."
        elif isinstance(error, OSError) and error.errno in (errno.ELOOP, errno.ENOTDIR):
            kind = "invalidPath"
            text = "Remote symlinks cannot be opened or traversed."
        elif text == CONFLICT:
            kind = "fileChanged"
        elif "2 MiB text limit" in text:
            kind = "fileTooLarge"
        elif "inside the remote worktree" in text or "Invalid relative path" in text:
            kind = "invalidPath"
        else:
            kind = "git" if request["action"] in ("status", "diff", "stage", "unstage", "branch", "history", "commitFiles") else "fileSystem"
        return {"error": {"kind": kind, "message": text[:1000]}}
