"""Explicit, scoped Git and GitHub operations using only the authenticated SSH host."""
from urllib.parse import urlsplit

GIT_ACTION_FIELDS = (
    "number,title,url,state,isDraft,reviewDecision,headRefName,baseRefName,"
    "mergeStateStatus,autoMergeRequest,statusCheckRollup,headRefOid,isCrossRepository"
)
THREADS_QUERY = """query($owner:String!,$repo:String!,$number:Int!){
  repository(owner:$owner,name:$repo){pullRequest(number:$number){reviewThreads(first:50){nodes{
    id path line isResolved isOutdated
    comments(first:50){nodes{id body createdAt url author{login}}}
  }}}}}
"""
THREAD_MUTATIONS = {
    "reply": "mutation($thread:ID!,$body:String!){addPullRequestReviewThreadReply(input:{pullRequestReviewThreadId:$thread,body:$body}){comment{id}}}",
    "resolve": "mutation($thread:ID!){resolveReviewThread(input:{threadId:$thread}){thread{id}}}",
    "unresolve": "mutation($thread:ID!){unresolveReviewThread(input:{threadId:$thread}){thread{id}}}",
}
HEAD_HASH = r"[0-9a-f]{40}|[0-9a-f]{64}"
NORMAL_GIT_TIMEOUT = 20
NETWORK_GIT_TIMEOUT = 65


class GitActionError(Exception):
    def __init__(self, kind, text):
        super().__init__(text)
        self.kind = kind


def denied(text, kind="changeRefused"):
    raise GitActionError(kind, text)


def host_tool(root, command, *, timeout, data=None, limit=3 * 1024 * 1024, tail=False):
    # Honor this host's own Git identity, hooks, signing, credential helpers and gh login.
    # Don't allow an SSH environment variable to redirect the repository or enable debug output.
    stripped = {"GH_REPO", "GH_HOST", "GH_DEBUG", "GH_FORCE_TTY", "GH_PAGER", "PAGER",
                "SSLKEYLOGFILE", "GCM_TRACE", "GCM_TRACE_SECRETS"}
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_") and k not in stripped}
    env.update(LC_ALL="C", GIT_TERMINAL_PROMPT="0", GIT_NO_LAZY_FETCH="1",
               GIT_EDITOR="true", GIT_SEQUENCE_EDITOR="true", GH_PROMPT_DISABLED="1",
               GH_NO_UPDATE_NOTIFIER="1", GH_NO_EXTENSION_UPDATE_NOTIFIER="1", NO_COLOR="1")
    with contextlib.ExitStack() as resources:
        stdin = subprocess.DEVNULL
        if data is not None:
            stdin = resources.enter_context(tempfile.TemporaryFile())
            stdin.write(data)
            stdin.seek(0)
        try:
            child = resources.enter_context(subprocess.Popen(
                command, cwd=root, stdin=stdin, stdout=subprocess.PIPE,
                stderr=subprocess.PIPE, env=env, start_new_session=True,
            ))
        except FileNotFoundError:
            if command[0] == "gh":
                denied("Install the GitHub CLI (gh) on this SSH host.", "ghNotInstalled")
            denied("Git is not installed on this SSH host.", "git")
        selector = resources.enter_context(selectors.DefaultSelector())
        stdout, stderr = bytearray(), bytearray()
        selector.register(child.stdout, selectors.EVENT_READ, (stdout, limit, tail))
        selector.register(child.stderr, selectors.EVENT_READ, (stderr, 16 * 1024, True))
        deadline = time.monotonic() + timeout
        cut = False
        try:
            while selector.get_map():
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise subprocess.TimeoutExpired(command[0], timeout)
                for key, _ in selector.select(remaining):
                    part = os.read(key.fd, 65536)
                    if not part:
                        selector.unregister(key.fileobj)
                        continue
                    buf, bound, retain_tail = key.data
                    buf.extend(part)
                    if len(buf) > bound:
                        if not retain_tail:
                            denied("The SSH host returned too much output to display safely.", "git")
                        del buf[:len(buf) - bound]
                        if buf is stdout:
                            cut = True
            status = child.wait(timeout=max(0.001, deadline - time.monotonic()))
        except (GitActionError, OSError, subprocess.TimeoutExpired) as error:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(child.pid, signal.SIGKILL)
            if isinstance(error, subprocess.TimeoutExpired):
                denied("The SSH operation timed out. Refresh before retrying to check whether it completed.", "git")
            raise
    return status, bytes(stdout).decode("utf-8", "replace"), bytes(stderr).decode("utf-8", "replace"), cut


# Even explicitly authorized Git network calls may not invoke a local repository, remote helper,
# arbitrary configured SSH command, recursive submodule transport, or redirect to another target.
TRANSPORT = [
    "-c", "protocol.allow=never", "-c", "protocol.https.allow=always",
    "-c", "protocol.ssh.allow=always", "-c", "protocol.ext.allow=never",
    "-c", "protocol.file.allow=never", "-c", "http.followRedirects=false",
    "-c", "http.sslVerify=true", "-c", "core.askPass=/bin/false",
    "-c", "maintenance.auto=false", "-c", "gc.auto=0",
    "-c", "core.sshCommand=ssh -oBatchMode=yes -oStrictHostKeyChecking=yes "
    "-oUpdateHostKeys=no -oClearAllForwardings=yes -oForwardAgent=no "
    "-oForwardX11=no -oGSSAPIDelegateCredentials=no -oPermitLocalCommand=no "
    "-oControlMaster=no -oControlPath=none -oConnectTimeout=8",
]


def host_git(root, args, *, network=False, timeout=None, data=None, ok=(0,), hooks=False):
    # Read-only probes must not run hooks or FSMonitor. Explicit writes deliberately keep them.
    options = [] if hooks else ["-c", "core.fsmonitor=false", "-c", "core.hooksPath=" + os.devnull]
    status, out, err, _ = host_tool(
        root, ["git", "--no-pager", "--no-optional-locks", f"--work-tree={root}", *options,
               *(TRANSPORT if network else []), *args],
        timeout=timeout or (NETWORK_GIT_TIMEOUT if network else NORMAL_GIT_TIMEOUT), data=data,
    )
    if status not in ok:
        diagnostic = (err + out).lower()
        # The output may include a secret-bearing remote URL or hook diagnostics. Never relay it.
        if any(word in diagnostic for word in ("non-fast-forward", "fetch first", "stale info")):
            denied("The destination branch changed. Fetch and review it before trying again.", "git")
        if any(word in diagnostic for word in ("conflict", "could not apply")):
            denied("Git reported a conflict on the SSH host.", "git")
        if any(word in diagnostic for word in ("gpg failed", "signing", "could not sign")):
            denied("Git could not sign on the SSH host. Check that host’s signing setup.", "git")
        if any(word in diagnostic for word in ("please tell me who you are", "author identity unknown")):
            denied("Configure your Git name and email on the SSH host first.", "git")
        if network or "authentication" in diagnostic:
            denied("Git could not reach or update the origin from the SSH host. Check its login, keys, and branch rules.", "git")
        denied("Git refused the operation on the SSH host. Check its Git and hook output in the worktree terminal.", "git")
    return out.rstrip("\n")


def current_branch(root):
    ref = git_line(root, ["symbolic-ref", "--quiet", "HEAD"], ok=(0, 1))
    prefix = "refs/heads/"
    if not ref.startswith(prefix):
        return None
    return branch_name(root, ref.removeprefix(prefix))


def named_branch(root):
    return current_branch(root) or denied("The SSH worktree is on a detached HEAD.", "pushUnavailable")


def config_value(root, key):
    value = host_git(root, ["config", "--get-all", key], ok=(0, 1))
    if "\n" in value or "\r" in value:
        denied("Git has ambiguous settings for the SSH worktree’s branch.")
    return value


def branch_details(root):
    branch = current_branch(root)
    remotes = host_git(root, ["remote"]).splitlines()
    remote = "origin" if "origin" in remotes else (remotes[0] if remotes else None)
    tracked_ref = upstream = None
    ahead = behind = 0
    rewritten = False
    if branch:
        tracker = config_value(root, f"branch.{branch}.remote")
        merge = config_value(root, f"branch.{branch}.merge")
        if tracker in remotes and merge.startswith("refs/heads/"):
            target = branch_name(root, merge.removeprefix("refs/heads/"))
            remote, tracked_ref = tracker, f"refs/remotes/{tracker}/{target}"
            upstream = f"{tracker}/{target}"
            if git_line(root, ["rev-parse", "--verify", "--quiet", tracked_ref], ok=(0, 1)):
                counts = git_line(root, ["rev-list", "--left-right", "--count", f"HEAD...{tracked_ref}"], ok=(0, 128))
                if counts:
                    ahead, behind = [int(item) for item in counts.split()]
                if ahead and behind:
                    old = set(git_line(root, ["rev-list", "--max-count=301", f"HEAD..{tracked_ref}"]).splitlines())
                    known = set(git_line(root, ["reflog", "show", "--format=%H", "-n", "300", "HEAD"]).splitlines())
                    rewritten = bool(old) and old <= known
    return {"branch": branch, "upstream": upstream, "ahead": ahead, "behind": behind,
            "remote": remote, "rewritten": rewritten}, tracked_ref


def remote_url(root, remote, *, push=False):
    if not remote or not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_.-]{0,79}", remote):
        denied("Choose a worktree with a named Git remote.", "pushUnavailable")
    values = host_git(root, ["remote", "get-url", *(["--push"] if push else []), "--all", "--", remote]).splitlines()
    if len(values) != 1:
        denied("The SSH worktree's remote must have a single destination.", "pushUnavailable")
    try:
        origin_url(values[0])
    except (WorkspaceError, ValueError):
        denied("Use a direct SSH or HTTPS Git remote without inline credentials on this host.", "pushUnavailable")
    return values[0]


def fetch_host(root, remote, *refspecs):
    remote_url(root, remote)
    host_git(root, ["fetch", "--quiet", "--no-tags", "--no-recurse-submodules",
                    "--no-write-fetch-head", "--no-prune", "--no-prune-tags", "--refmap=",
                    "--", remote, *refspecs], network=True)


def git_fetch(root, remote):
    fetch_host(root, remote, f"+refs/heads/*:refs/remotes/{remote}/*")


def push_host(root, *, force=False, expected_branch=None):
    sync, tracked_ref = branch_details(root)
    branch = sync["branch"] or denied("The SSH worktree is on a detached HEAD.", "pushUnavailable")
    if expected_branch is not None and branch != expected_branch:
        denied("The SSH worktree changed branches. Refresh before pushing.")
    remote = sync["remote"]
    upstream = sync["upstream"]
    if upstream is not None and upstream != f"{remote}/{branch}":
        denied("The upstream has a different branch name. Push explicitly in the SSH worktree’s terminal.", "pushUnavailable")
    push_url = remote_url(root, remote, push=True)
    args = ["push", "--no-follow-tags", "--recurse-submodules=no"]
    if force:
        if not tracked_ref or not sync["rewritten"]:
            denied("A force push is only available for a confirmed local rewrite of this branch.")
        expected = git_line(root, ["rev-parse", "--verify", tracked_ref])
        if not re.fullmatch(HEAD_HASH, expected):
            denied("The expected remote branch could not be verified.")
        # Check the exact lease object too: an automatic fetch racing this action could have
        # observed someone else's push after branch_details() checked the previous tracking ref.
        if expected not in git_line(root, ["reflog", "show", "--format=%H", "-n", "300", "HEAD"]).splitlines():
            denied("Git fetched a new commit on the remote branch. Review it before trying again.")
        args.append(f"--force-with-lease=refs/heads/{branch}:{expected}")
    elif sync["behind"]:
        denied("The remote branch is ahead. Pull or review it before pushing.", "git")
    head = git_line(root, ["rev-parse", "--verify", "HEAD"])
    # One exact destination. Never inherit push.default, remote.*.push, push.followTags or mirror.
    fetch_url = remote_url(root, remote)
    if push_url != fetch_url:
        try:
            same_repo = github_slug(push_url).lower() == github_slug(fetch_url).lower()
        except GitActionError:
            same_repo = False
        if not same_repo:
            # The two protocols can reach one GitHub repo, but two different origins would
            # advance a branch in one repository while refreshing tracking for another.
            denied("The push and fetch destinations differ on this SSH checkout. Use its terminal.", "pushUnavailable")
    if config_value(root, f"remote.{remote}.mirror").lower() in ("true", "1", "yes", "on"):
        denied("Lynx will not push a mirror from an SSH checkout.")
    if current_branch(root) != branch:
        denied("The SSH worktree changed branches. Refresh before pushing.")
    tracking = f"refs/remotes/{remote}/{branch}"
    old_tip = git_line(root, ["rev-parse", "--verify", "--quiet", tracking], ok=(0, 1))
    host_git(root, [*args, "--", remote, f"{head}:refs/heads/{branch}"], network=True, hooks=True)
    if upstream is None:
        # Git cannot --set-upstream with a detached object-id refspec. Record only this successful
        # push's same-name destination, using the existing host config/backend. Don't overwrite
        # a tracking assignment that appeared concurrently in the terminal.
        if not config_value(root, f"branch.{branch}.remote") and not config_value(root, f"branch.{branch}.merge"):
            host_git(root, ["config", f"branch.{branch}.remote", remote])
            host_git(root, ["config", f"branch.{branch}.merge", f"refs/heads/{branch}"])
    # Old managed caches had no fetch refspec; don't need a second network round
    # trip to remember what was just pushed. A newer concurrent fetch always wins.
    with contextlib.suppress(GitActionError, WorkspaceError):
        git_run(root, ["update-ref", tracking, head, old_tip or ("0" * len(head))])


def git_state_path(root, marker):
    return os.path.join(root, git_line(root, ["rev-parse", "--git-path", marker]))


def reject_in_progress(root):
    for marker in ("MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply", "sequencer"):
        if os.path.lexists(git_state_path(root, marker)):
            denied("Another Git operation is in progress. Finish it in the SSH worktree’s terminal first.")


def pull_host(root, kind):
    if kind not in ("fastForward", "rebase"):
        denied("Choose a valid Git pull mode.")
    sync, ref = branch_details(root)
    branch = sync["branch"]
    if ref is None or branch is None:
        denied("The SSH worktree branch has no upstream to pull from.", "pushUnavailable")
    reject_in_progress(root)
    if git_run(root, ["status", "--porcelain=v1", "--untracked-files=all", "--ignore-submodules=all"]):
        denied("Commit or stash changes on the SSH host before pulling.")
    if kind == "rebase" and sync["rewritten"]:
        denied("This branch already rewrote its published commits. Review the divergence before pulling.")
    remote = sync["remote"]
    upstream = sync["upstream"].removeprefix(remote + "/")
    fetch_host(root, remote, f"+refs/heads/{upstream}:{ref}")
    tip = git_line(root, ["rev-parse", "--verify", ref + "^{commit}"])
    if current_branch(root) != branch:
        denied("The SSH worktree changed branches. Refresh before pulling.")
    reject_in_progress(root)
    if kind == "fastForward":
        host_git(root, ["merge", "--ff-only", "--", tip], hooks=True)
    else:
        try:
            host_git(root, ["rebase", "--no-autostash", "--no-update-refs", "--", tip],
                     hooks=True, timeout=65)
        except GitActionError as error:
            if any(os.path.lexists(git_state_path(root, marker)) for marker in ("rebase-merge", "rebase-apply")):
                try:
                    host_git(root, ["rebase", "--abort"], hooks=True)
                except GitActionError:
                    denied("Git could not undo a rebase on the SSH host. Open its terminal and check git status.", "git")
            raise error


def commit_host(root, args):
    branch = named_branch(root)
    reject_in_progress(root)
    message = args["message"]
    if not isinstance(message, str) or not 0 < len(message) <= 12_100 or "\0" in message:
        denied("Enter a valid Git commit message.", "invalidCommit")
    flags = ["commit", "--cleanup=whitespace", "-F", "-"]
    if args["amend"]:
        head = git_line(root, ["rev-parse", "--verify", "--quiet", "HEAD"], ok=(0, 1))
        if not head:
            denied("There is no commit to amend yet.")
        sync, _ = branch_details(root)
        if not args["allowPushed"] and sync["upstream"] is not None and sync["ahead"] == 0:
            denied("This commit is already published. Confirm amending it first.")
        flags.append("--amend")
    elif not git_run(root, ["diff", "--cached", "--name-only", "--no-ext-diff", "--no-textconv"]):
        denied("Nothing is staged to commit.", "invalidCommit")
    if current_branch(root) != branch:
        denied("The SSH worktree changed branches. Refresh before committing.")
    host_git(root, flags, data=message.encode("utf-8"), hooks=True, timeout=45)


def github_slug(url):
    if "://" in url:
        parts = urlsplit(url)
        host, path = parts.hostname, parts.path
        expected = {"https": ("github.com", (None, 443)),
                    "ssh": ("github.com", (None, 22))}
        standard, ports = expected[parts.scheme]
        if parts.port not in ports or host != standard:
            if not (parts.scheme == "ssh" and host == "ssh.github.com" and parts.port == 443):
                denied("Use a direct github.com origin for SSH-worktree pull requests.", "ghNoRemote")
    else:
        host, path = url.split("@", 1)[1].split(":", 1)
        if host.lower() != "github.com":
            denied("Use a direct github.com origin for SSH-worktree pull requests.", "ghNoRemote")
    slug = path.strip("/").removesuffix(".git")
    if not re.fullmatch(r"[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,37}[a-zA-Z0-9])?/[a-zA-Z0-9_.-]{1,100}", slug):
        denied("This SSH checkout has no valid GitHub origin.", "ghNoRemote")
    if slug.split("/", 1)[1] in (".", ".."):
        denied("This SSH checkout has no valid GitHub origin.", "ghNoRemote")
    return slug


def github_repo(root):
    remotes = host_git(root, ["remote"]).splitlines()
    remote = "origin" if "origin" in remotes else remotes[0] if len(remotes) == 1 else None
    if remote is None:
        denied("This SSH checkout has no unambiguous GitHub origin.", "ghNoRemote")
    try:
        return remote, github_slug(remote_url(root, remote))
    except GitActionError:
        denied("Use a direct github.com origin for pull requests in this SSH worktree.", "ghNoRemote")


def gh(root, args, *, data=None, timeout=35, tail=False):
    status, out, err, cut = host_tool(
        root, ["gh", *args], data=data, timeout=timeout,
        limit=500_000 if tail else 3 * 1024 * 1024, tail=tail,
    )
    if status:
        diagnostic = err.lower()
        if any(token in diagnostic for token in ("auth login", "not logged", "http 401", "bad credentials")):
            denied("Sign in with gh auth login on the SSH host.", "ghNotLoggedIn")
        if "already exists" in diagnostic:
            denied("This branch already has a pull request.", "pullRequestExists")
        if "no commits between" in diagnostic:
            denied("The branch has no commits beyond the selected base.", "noDifference")
        if any(token in diagnostic for token in ("protected", "required check", "not mergeable", "review required")):
            denied("GitHub’s branch rules are blocking the merge. Review the checks on GitHub.", "pullRequest")
        denied("GitHub refused the operation on the SSH host. Check that host’s gh login and repository permissions.", "pullRequest")
    return (out, cut) if tail else out


def gh_pr(root, repo, command, args, **kwargs):
    return gh(root, ["pr", command, f"--repo=github.com/{repo}", *args], **kwargs)


def gh_api(root, endpoint, **kwargs):
    return gh(root, ["api", "--hostname=github.com", endpoint], **kwargs)


def graphql(root, query, variables):
    return gh(root, ["api", "--hostname=github.com", "graphql", "--method=POST", "--input=-"],
              data=json.dumps({"query": query, "variables": variables}).encode("ascii"))


def current_pr(root, repo, branch):
    if branch is None:
        return None
    prs = json.loads(gh_pr(root, repo, "list",
                         ["--state=all", f"--head={branch}", "--limit=20", f"--json={GIT_ACTION_FIELDS}"]))
    matches = [pr for pr in prs if pr["headRefName"] == branch and pr["isCrossRepository"] is False]
    result = next((pr for pr in matches if pr["state"] == "OPEN"), matches[0] if matches else None)
    if result is not None:
        result["statusCheckRollup"] = result.get("statusCheckRollup") or []
    return result


def verify_pr(root, slug, branch, number, head=None):
    pr = current_pr(root, slug, branch)
    if (pr is None or pr["number"] != number
            or (head is not None and pr["headRefOid"] != head)):
        denied("The pull request changed or is not on this worktree’s branch. Reload before retrying.")
    return pr


def pr_refs(root, remote, head):
    prefix = f"refs/remotes/{remote}/"
    refs = git_line(root, ["for-each-ref", "--format=%(refname)", "--count=110", prefix]).splitlines()
    bases = sorted({line.removeprefix(prefix) for line in refs if line.startswith(prefix)} - {"HEAD"})[:100]
    target = git_line(root, ["symbolic-ref", "--quiet", prefix + "HEAD"], ok=(0, 1)).removeprefix(prefix)
    default = next((name for name in [target, "main", "master", *bases] if name in bases and name != head), head)
    return bases, default


def pr_form(root, remote, branch):
    bases, base = pr_refs(root, remote, branch)
    if not bases:
        git_fetch(root, remote)
        bases, base = pr_refs(root, remote, branch)
    if not bases:
        denied("The GitHub origin has no branch to use as a pull request base.", "noDifference")
    subjects = git_line(root, ["log", "-n2", "--format=%s", f"refs/remotes/{remote}/{base}..HEAD"],
                        ok=(0, 128)).splitlines()
    suggest = subjects[0] if len(subjects) == 1 else branch.replace("-", " ").replace("_", " ")
    sync, _ = branch_details(root)
    if sync["remote"] != remote or (sync["upstream"] and sync["upstream"] != f"{remote}/{branch}"):
        denied("This branch tracks a different remote or name. Publish it to its matching GitHub origin in the terminal.", "pushUnavailable")
    return {"headBranch": branch, "remote": remote, "bases": bases, "defaultBase": base,
            "needsPush": sync["upstream"] is None or sync["ahead"] > 0,
            "suggestedTitle": suggest[:1].upper() + suggest[1:] if len(subjects) != 1 else suggest}


def threads_json(root, slug, number):
    owner, repository = slug.split("/")
    return graphql(root, THREADS_QUERY, {"owner": owner, "repo": repository, "number": number})


def text_body(body):
    if not isinstance(body, str) or "\0" in body or not body.strip() or len(body) > 60_000:
        denied("Enter a non-empty comment of at most 60,000 characters.")
    return body


def pr_operation(root, name, args):
    remote, slug = github_repo(root)
    branch = current_branch(root)
    if name == "pr":
        return current_pr(root, slug, branch)
    if name == "mergeMethods":
        return json.loads(gh(root, ["repo", "view", f"github.com/{slug}", "--json",
                                    "mergeCommitAllowed,squashMergeAllowed,rebaseMergeAllowed"]))
    if not branch:
        denied("The SSH worktree is on a detached HEAD.", "pushUnavailable")
    if name == "prForm":
        return pr_form(root, remote, branch)
    if name == "createPr":
        base = branch_name(root, args["base"])
        form = pr_form(root, remote, branch)
        if base == branch or base not in form["bases"]:
            denied("Select a different branch published on the GitHub origin.", "invalidPullRequest")
        pr = current_pr(root, slug, branch)
        if pr and pr["state"] == "OPEN":
            denied("This branch already has an open pull request.", "pullRequestExists")
        if form["needsPush"]:
            push_host(root, expected_branch=branch)
        if current_branch(root) != branch:
            denied("The SSH worktree changed branches. Refresh before creating the pull request.")
        text = gh_pr(root, slug, "create",
                     [f"--base={base}", f"--head={branch}", f"--title={args['title']}",
                      "--body-file=-", *(["--draft"] if args["draft"] else [])],
                     data=args["body"].encode("utf-8"), timeout=45)
        pat = rf"https://github\.com/{re.escape(slug)}/pull/[0-9]+"
        link = next((line.strip() for line in reversed(text.splitlines())
                     if re.fullmatch(pat, line.strip(), flags=re.IGNORECASE)), None)
        if link is None:
            denied("GitHub did not confirm the link. Refresh before creating another pull request.", "pullRequest")
        return {"url": link}
    if name in ("reply", "resolve", "unresolve"):
        pr = current_pr(root, slug, branch)
        if pr is None:
            denied("There is no pull request on this SSH worktree’s branch.")
        thread = args["thread"]
        if not isinstance(thread, str) or not re.fullmatch(r"[a-zA-Z0-9_-]{1,100}", thread):
            denied("Choose a valid GitHub review thread.")
        payload = json.loads(threads_json(root, slug, pr["number"]))
        nodes = payload["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"]
        if not any(item["id"] == thread for item in nodes):
            denied("This review thread is not on the current pull request. Reload before retrying.")
        variables = {"thread": thread}
        if name == "reply":
            variables["body"] = text_body(args["body"])
        graphql(root, THREAD_MUTATIONS[name], variables)
        return None
    if name == "checkLog":
        pr = current_pr(root, slug, branch)
        link = args["detailsUrl"]
        if pr is None or not any(link == check.get("detailsUrl") for check in pr["statusCheckRollup"]):
            denied("The GitHub Actions job is not listed on this worktree’s current pull request.")
        pat = rf"https://github\.com/{re.escape(slug)}/actions/runs/[0-9]+/job/([0-9]+)(?:[?#][^\s]*)?"
        match = re.fullmatch(pat, link, flags=re.IGNORECASE)
        if not match:
            denied("That check does not point to a job on this GitHub origin.")
        out, cut = gh(root, ["run", "view", f"--repo=github.com/{slug}",
                            f"--job={match[1]}", "--log-failed" if args["failedOnly"] else "--log"],
                      timeout=75, tail=True)
        return {"text": out, "truncated": cut}
    number = args["number"]
    if not isinstance(number, int) or not 1 <= number <= 4_294_967_295:
        denied("Choose a valid pull request number.")
    if name == "prFiles":
        page = args["page"]
        head = args["head"]
        if not 1 <= page <= 100 or not re.fullmatch(HEAD_HASH, head):
            denied("Choose a valid pull request head and file page.")
        verify_pr(root, slug, branch, number, head)
        raw = gh_api(root, f"repos/{slug}/pulls/{number}/files?per_page=30&page={page}")
        verify_pr(root, slug, branch, number, head)
        return raw
    if name == "prDiscussion":
        verify_pr(root, slug, branch, number)
        view = gh_pr(root, slug, "view", [str(number), "--json=comments,reviews"])
        try:
            threads = threads_json(root, slug, number)
        except GitActionError:
            threads = ""
        return {"view": view, "threads": threads}
    if name == "prComment":
        verify_pr(root, slug, branch, number)
        gh_pr(root, slug, "comment", [str(number), "--body-file=-"],
              data=text_body(args["body"]).encode("utf-8"))
        return None
    if name == "prAction":
        action = args["action"]
        head = args.get("head")
        if action["kind"] == "merge":
            if not head or not re.fullmatch(HEAD_HASH, head):
                denied("Reload the pull request and confirm the displayed commit before merging.")
            verify_pr(root, slug, branch, number, head)
            if action["method"] not in ("squash", "merge", "rebase"):
                denied("Choose an allowed GitHub merge method.")
            gh_pr(root, slug, "merge",
                  [str(number), f"--{action['method']}", f"--match-head-commit={head}",
                   *(["--auto"] if action["auto"] else [])], timeout=75)
        else:
            verify_pr(root, slug, branch, number)
            simple = {"close": ("close", []), "reopen": ("reopen", []),
                      "markReady": ("ready", []), "markDraft": ("ready", ["--undo"])}
            if action["kind"] not in simple:
                denied("Choose a supported pull request action.")
            command, flags = simple[action["kind"]]
            gh_pr(root, slug, command, [str(number), *flags])
        return None
    denied("This pull request operation is not available for SSH worktrees.")


def git_actions_dispatch(request):
    try:
        root = bound_path(request["checkout"])
        name, args = request["action"], request["args"]
        if name == "branch":
            result = branch_details(root)[0]
        elif name == "lastMessage":
            text = git_line(root, ["log", "-1", "--format=%B"])
            summary, _, description = text.partition("\n")
            result = {"summary": summary.strip(), "description": description.strip()}
        elif name == "commit":
            result = commit_host(root, args)
        elif name == "fetch":
            remote = branch_details(root)[0]["remote"]
            result = git_fetch(root, remote) if remote else None
        elif name in ("push", "forcePush"):
            result = push_host(root, force=name == "forcePush")
        elif name == "pull":
            result = pull_host(root, args["kind"])
        else:
            result = pr_operation(root, name, args)
        return {"data": result}
    except GitActionError as error:
        return {"error": {"kind": error.kind, "message": str(error)}}
    except (WorkspaceError, OSError, UnicodeError, ValueError, KeyError, TypeError):
        return {"error": {"kind": "git", "message": "Could not verify this Git operation on the registered SSH checkout. Refresh and check the host’s Git setup."}}
