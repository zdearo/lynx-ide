"""Managed remote Git acquisition; prepended to the project helper, not loaded from a host file."""

from urllib.parse import urlsplit
import ipaddress
import tempfile


BOOTSTRAP_ROOT = ".lynx-remote-workspaces"
NETWORK_LIMIT = 65
CONFIG_KEYS = {
    "core.bare",
    "core.filemode",
    "core.logallrefupdates",
    "core.repositoryformatversion",
    "extensions.objectformat",
    "remote.origin.url",
    "remote.origin.fetch",
}
ORIGIN_FETCH = "+refs/heads/*:refs/remotes/origin/*"
NETWORK_OPTIONS = (
    "-c", "protocol.https.allow=always",
    "-c", "protocol.ssh.allow=always",
    "-c", "http.followRedirects=false",
    "-c", "http.sslVerify=true",
    "-c", "http.lowSpeedLimit=1",
    "-c", "http.lowSpeedTime=20",
    "-c", "credential.helper=",
    "-c", "core.askPass=/bin/false",
    "-c", "submodule.recurse=false",
    "-c", "maintenance.auto=false",
    "-c", "gc.auto=0",
    "-c",
    "core.sshCommand=ssh -oBatchMode=yes -oStrictHostKeyChecking=yes "
    "-oUpdateHostKeys=no -oClearAllForwardings=yes -oForwardAgent=no "
    "-oForwardX11=no -oGSSAPIDelegateCredentials=no -oPermitLocalCommand=no "
    "-oControlMaster=no -oControlPath=none -oConnectTimeout=8",
)
BAD_ORIGIN = "Choose a direct HTTPS or SSH Git origin, without a password, token, query, or fragment."


def origin_url(value):
    if not isinstance(value, str) or not re.fullmatch(r"[a-zA-Z0-9_.+~:@/\[\]-]{1,2048}", value):
        reject(BAD_ORIGIN)
    if value.startswith(("https://", "ssh://")):
        parsed = urlsplit(value)
        host, user, path = parsed.hostname, parsed.username, parsed.path
        if (not host or parsed.password is not None or parsed.port == 0
                or parsed.netloc.endswith(":") or (parsed.scheme == "https" and "@" in parsed.netloc)):
            reject(BAD_ORIGIN)
        if "@" in parsed.netloc and user == "":
            reject(BAD_ORIGIN)
        if ":" in host:
            ipaddress.IPv6Address(host)
            host = "ipv6"
    else:
        match = re.fullmatch(r"([^@]+)@([^:]+):(.+)", value)
        if match is None:
            reject(BAD_ORIGIN)
        user, host, path = match.groups()
    if (not re.fullmatch(r"[a-zA-Z0-9_.-]+", host) or host.startswith("-")
            or not re.search(r"[a-zA-Z0-9]", host)
            or (user is not None and not re.fullmatch(r"[a-zA-Z0-9_.][a-zA-Z0-9_.-]*", user))
            or not re.fullmatch(r"[a-zA-Z0-9_.+~/\-]+", path)
            or not path.strip("/") or any(part in (".", "..") for part in path.split("/"))):
        reject(BAD_ORIGIN)
    return value, path.rstrip("/").rsplit("/", 1)[-1].removesuffix(".git") or "project"


def branch_name(path, value):
    if (not isinstance(value, str) or not value or len(value.encode("utf-8")) > 256
            or value.startswith("-") or value == "HEAD"):
        reject("Choose a valid named Git branch.")
    try:
        git_run(path, ["check-ref-format", "refs/heads/" + value])
    except WorkspaceError:
        reject("Choose a valid named Git branch.")
    return value


def private_directory(parent, name):
    with directory(parent, []) as parent_fd:
        with contextlib.suppress(FileExistsError):
            os.mkdir(name, 0o700, dir_fd=parent_fd)
        fd = os.open(name, OPEN_DIR, dir_fd=parent_fd)
        try:
            st = os.fstat(fd)
            if st.st_uid != os.geteuid() or st.st_mode & 0o022:
                reject("The managed Lynx directory must be private to your remote account.")
        finally:
            os.close(fd)
    return os.path.join(parent, name)


def fingerprint(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def slug(value):
    name = re.sub(r"[^a-zA-Z0-9_.-]", "-", value).strip(".-")[:48] or "workspace"
    return f"{name}-{fingerprint(value)[:16]}"


def network_git(path, args):
    try:
        return git_run(path, args, overrides=NETWORK_OPTIONS, timeout=NETWORK_LIMIT)
    except WorkspaceError as error:
        detail = str(error)
        if "couldn't find remote ref" in detail or "exit status 2" in detail:
            reject("That base branch is not published on the Git origin.")
        if "timed out" in detail:
            reject("The SSH host timed out while reading the Git origin. Try again.")
        # Do not relay libcurl/SSH diagnostics that may include configuration or secrets.
        reject("The SSH host could not read the Git origin. Check repository access and trusted SSH keys on that host.")


def advertised_ref(workspace, origin, requested):
    # Explicit nonexistent git-dir keeps discovery away from the user's own repos/config.
    with tempfile.TemporaryDirectory(prefix=".origin-", dir=workspace) as probe:
        ref = "HEAD" if requested is None else "refs/heads/" + requested
        data = network_git(
            probe,
            ["--git-dir=" + os.path.join(probe, "isolated.git"),
             "ls-remote", "--symref", "--", origin, ref],
        )
    published = ref
    commit = None
    for line in data.decode("utf-8").splitlines():
        value, sep, name = line.partition("\t")
        if not sep or name != ref:
            continue
        if value.startswith("ref: "):
            published = value.removeprefix("ref: ")
        elif re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", value):
            commit = value
    if not published.startswith("refs/heads/") or commit is None:
        reject("Choose a branch published on origin. The origin may be empty or its default branch is not set.")
    branch = branch_name(workspace, published.removeprefix("refs/heads/"))
    return branch, 40 if len(commit) == 40 else 64


def repository_config(repo, origin):
    with directory(repo, []) as repo_fd:
        fd = os.open("config", os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW, dir_fd=repo_fd)
        with os.fdopen(fd, "rb") as file:
            st = os.fstat(file.fileno())
            if not stat.S_ISREG(st.st_mode) or st.st_nlink != 1 or st.st_size > 64 * 1024:
                reject("The managed remote repository configuration is no longer trusted.")
        # Refuse configured object alternates before running Git operations.
        with os.fdopen(os.open("HEAD", os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW, dir_fd=repo_fd), "rb") as head:
            if not stat.S_ISREG(os.fstat(head.fileno()).st_mode):
                reject("The managed remote repository Git metadata changed.")
    with directory(repo, ["objects", "info"]) as info_fd:
        for name in ("alternates", "http-alternates"):
            try:
                os.stat(name, dir_fd=info_fd, follow_symlinks=False)
            except FileNotFoundError:
                continue
            reject("The managed remote repository contains an unexpected object alternate.")
    config = git_run(
        os.path.dirname(repo),
        ["config", "--no-includes", "--null", "--file", os.path.join(repo, "config"), "--list"],
    )
    keys = {}
    for line in config.decode("utf-8").split("\0"):
        if not line:
            continue
        key, sep, value = line.partition("\n")
        if not sep or key in keys:
            reject("The managed remote repository configuration changed. Open it manually rather than reusing this cache.")
        if key not in CONFIG_KEYS:
            # Publishing from the normal Changes panel records only same-name
            # tracking on origin. No other section can install hooks/helpers.
            tracking = re.fullmatch(r"branch\.(.+)\.(remote|merge)", key)
            if tracking is None:
                reject("The managed remote repository configuration changed. Open it manually rather than reusing this cache.")
            name = branch_name(repo, tracking[1])
            expected = "origin" if tracking[2] == "remote" else "refs/heads/" + name
            if value != expected:
                reject("The managed remote repository changed upstream settings. Open it manually rather than reusing this cache.")
        if key == "remote.origin.fetch" and value != ORIGIN_FETCH:
            reject("The managed remote repository changed its origin fetch scope.")
        keys[key] = value
    if keys.get("core.bare") != "true" or keys.get("remote.origin.url") != origin:
        reject("The managed remote repository no longer belongs to the configured origin.")
    if git_line(repo, ["rev-parse", "--is-bare-repository"]) != "true":
        reject("The managed remote repository is no longer bare.")


def prepare_repository(workspace, origin, object_size):
    repo = os.path.join(workspace, "repo.git")
    if not os.path.lexists(repo):
        with tempfile.TemporaryDirectory(prefix=".initializing-", dir=workspace) as temporary:
            args = ["init", "--quiet", "--bare", "--template="]
            if object_size == 64:
                args.append("--object-format=sha256")
            pending = os.path.join(temporary, "repo.git")
            git_run(temporary, [*args, pending])
            git_run(pending, ["config", "--local", "remote.origin.url", origin])
            git_run(pending, ["config", "--local", "remote.origin.fetch", ORIGIN_FETCH])
            repository_config(pending, origin)
            os.rename(pending, repo)
    repository_config(repo, origin)
    return repo


def fetch_branch(repo, origin, branch):
    published = "refs/heads/" + branch
    tracking = "refs/remotes/origin/" + branch
    network_git(
        repo,
        ["fetch", "--quiet", "--no-tags", "--no-recurse-submodules",
         "--no-write-fetch-head", "--", origin, f"+{published}:{tracking}"],
    )
    return git_line(repo, ["rev-parse", "--verify", tracking + "^{commit}"])


def chosen_commit(repo, remote_tip, exact):
    if exact is None:
        return remote_tip
    if not isinstance(exact, str) or not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", exact):
        reject("The selected local branch does not name a valid Git commit.")
    published = git_line(repo, ["rev-parse", "--verify", "--quiet", exact + "^{commit}"], ok=(0, 1))
    if published != exact:
        reject("The selected local branch has commits not published on origin. Publish them or choose the origin branch.")
    # Git prints no output for either ancestry result; a branch containing the
    # commit always emits that exact merge base when the two are compared.
    if git_line(repo, ["merge-base", exact, remote_tip], ok=(0, 1)) != exact:
        reject("The selected local branch has commits not published on origin. Publish them or choose the origin branch.")
    return exact


def previous_worktree(path, repo, branch):
    if not os.path.lexists(path):
        return None
    with directory(path, []):
        checkout = inspect_checkout(path)
    if (checkout["path"] != path or checkout["gitCommonDir"] != repo
            or checkout["gitIdentity"] != git_identity(repo)
            or (branch is not None and checkout["branch"] != branch)):
        reject("The managed worktree path already belongs to another checkout. It was not changed.")
    return checkout


def bootstrap_dispatch(request):
    origin, label = origin_url(request["origin"])
    clone = request["operation"] == "cloneProject"
    home = os.path.realpath(os.path.expanduser("~"))
    if not os.path.isabs(home) or not os.path.isdir(home):
        reject("The SSH account does not have a usable home directory.")
    managed = private_directory(home, BOOTSTRAP_ROOT)
    # The human-readable name may collide, but the repository identity uses the URL.
    workspace = private_directory(managed, f"{slug(label)}-{fingerprint(origin)[:24]}")

    with directory(workspace, []) as locked:
        deadline = time.monotonic() + 90
        while True:
            try:
                fcntl.flock(locked, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except BlockingIOError:
                if time.monotonic() >= deadline:
                    reject("Another worktree is still being prepared on this host. Try again shortly.")
                time.sleep(0.1)

        if clone:
            branch = None
            requested = exact = None
            leaf = "project"
        else:
            branch = branch_name(workspace, request["branch"])
            requested = branch_name(workspace, request["publishedBase"])
            exact = request.get("expectedBase")
            leaf = "work-" + slug(branch)
        worktrees = private_directory(workspace, "worktrees")
        target = os.path.join(worktrees, leaf)
        intent_file = os.path.join(workspace, leaf + ".json")
        # A retry of the same operation may return a previous checkout, even
        # if its branch has since received commits. A different base is never substituted.
        intent = {"operation": request["operation"], "branch": branch, "base": requested, "commit": exact}
        if os.path.lexists(target):
            repo = os.path.join(workspace, "repo.git")
            repository_config(repo, origin)
            with os.fdopen(os.open(intent_file, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as saved:
                if not stat.S_ISREG(os.fstat(saved.fileno()).st_mode):
                    reject("The managed worktree record changed.")
                if json.loads(saved.read(8192)) != intent:
                    reject("This branch already has a remote worktree prepared from another base.")
            return previous_worktree(target, repo, branch)

        published, object_size = advertised_ref(workspace, origin, requested)
        repo = prepare_repository(workspace, origin, object_size)
        remote_tip = fetch_branch(repo, origin, published)
        start = chosen_commit(repo, remote_tip, exact)
        branch = published if clone else branch
        # Use a same-directory atomic intent write to distinguish lost responses
        # from a different request for an already-created branch.
        with tempfile.NamedTemporaryFile(dir=workspace, prefix=".intent-", delete=False) as marker:
            marker.write(json.dumps(intent).encode("ascii"))
            marker.flush()
            os.fsync(marker.fileno())
        try:
            os.replace(marker.name, intent_file)
        finally:
            with contextlib.suppress(FileNotFoundError):
                os.unlink(marker.name)
        git_run(
            repo, ["worktree", "add", "--no-track", "-b", branch, "--", target, start],
            overrides=no_filters(repo), timeout=35,
        )
        if clone:
            # A cloned default branch already exists on origin; opening it
            # must not show an invitation to publish it again as a new branch.
            git_run(repo, ["config", "--local", f"branch.{branch}.remote", "origin"])
            git_run(repo, ["config", "--local", f"branch.{branch}.merge", f"refs/heads/{branch}"])
            git_run(repo, ["symbolic-ref", "refs/remotes/origin/HEAD", f"refs/remotes/origin/{branch}"])
        return previous_worktree(target, repo, branch)
