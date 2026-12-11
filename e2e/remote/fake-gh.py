#!/usr/bin/env python3
"""Test-only gh executable with a per-SSH-account, on-disk GitHub simulation."""

import json
import os
from pathlib import Path
import subprocess
import sys

REPO = "lynx-fixture/sandbox"
BRANCH = "feat/ssh-pr"
BASE = "main"
NUMBER = 7
URL = f"https://github.com/{REPO}/pull/{NUMBER}"
CHECK = f"https://github.com/{REPO}/actions/runs/23/job/781"
THREAD = "PRRT_fixturE"
EXPECTED_FIELDS = set(
    "number,title,url,state,isDraft,reviewDecision,headRefName,baseRefName,"
    "mergeStateStatus,autoMergeRequest,statusCheckRollup,headRefOid,isCrossRepository".split(",")
)


def fixture_error(message):
    print(message, file=sys.stderr)
    sys.exit(1)


def check(condition, message):
    if not condition:
        fixture_error("unexpected fake gh request: " + message)


def reply(data):
    print(json.dumps(data, ensure_ascii=False))


def flag(args, name):
    values = [arg.removeprefix(name + "=") for arg in args if arg.startswith(name + "=")]
    values.extend(args[index + 1] for index, arg in enumerate(args[:-1]) if arg == name)
    check(len(values) == 1, f"exactly one {name} flag")
    return values[0]


def save(path, state, mutation, **values):
    state["writes"].append({"mutation": mutation, **values})
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps(state), encoding="utf-8")
    temporary.replace(path)


def run():
    # Without a fixture account the executable can prove ghNotLoggedIn, never reading real gh credentials.
    path = Path.home() / ".lynx-test-gh.json"
    if not path.is_file():
        fixture_error("To get started with GitHub CLI, please run: gh auth login")
    check(os.getenv("LYNX_FIXTURE_HOST") == "alpha", "wrong SSH account")
    check(os.getenv("GH_PROMPT_DISABLED") == "1", "gh must be noninteractive")
    for key in ("GH_REPO", "GH_HOST", "GH_DEBUG", "GH_TOKEN", "GITHUB_TOKEN", "GIT_DIR", "GH_FORCE_TTY"):
        check(key not in os.environ, f"unexpected inherited variable: {key}")
    logged_cwd = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()
    check(logged_cwd == os.getcwd(), "gh did not execute in the registered checkout")
    origin = subprocess.check_output(["git", "remote", "get-url", "origin"], text=True).strip()
    check(origin == f"git@github.com:{REPO}.git", "GitHub operation must use the registered repo")

    state = json.loads(path.read_text(encoding="utf-8"))
    pr = state.get("pr")
    args = sys.argv[1:]
    family = args[0]

    if family == "repo":
        check(args == ["repo", "view", "--json",
                       "mergeCommitAllowed,squashMergeAllowed,rebaseMergeAllowed"], "merge methods")
        return reply({"mergeCommitAllowed": True, "squashMergeAllowed": True, "rebaseMergeAllowed": False})

    if family == "run":
        check(args == ["run", "view", "--job", "781", "--log-failed"], "job log")
        print("fixture\tTest\t2026-12-10T00:00:00Z START-SHOULD-BE-TRUNCATED")
        for _ in range(261):
            print("fixture\tTest\t2026-12-10T00:00:00Z " + "-" * 2000)
        print("fixture\tTest\t2026-12-10T00:00:01Z FINAL-FAILED-STEP")
        return

    if family == "api":
        if "graphql" in args:
            if "--input=-" in args:
                check("--method=POST" in args, "GraphQL mutation must use POST")
                data = json.load(sys.stdin)
                query = data["query"]
                variables = data["variables"]
            else:
                variables = dict(args[index + 1].split("=", 1)
                                 for index, arg in enumerate(args[:-1]) if arg in ("-F", "-f"))
                query = variables.pop("query")
                check(variables == {"owner": "{owner}", "repo": "{repo}", "number": str(NUMBER)},
                      "scoped review thread query")
                variables = {"owner": "lynx-fixture", "repo": "sandbox", "number": NUMBER}
            check(query.count("{") == query.count("}"), "unbalanced GraphQL query")
            comment = {"id": "PRRC_fixture", "body": "Inline review", "createdAt": "2026-12-10T00:00:00Z",
                       "url": URL + "#discussion_r1", "author": {"login": "reviewer"}}
            if query.lstrip().startswith("query"):
                check(variables == {"owner": "lynx-fixture", "repo": "sandbox", "number": NUMBER}
                      and "reviewThreads" in query, "scoped review thread query")
                nodes = [{"id": THREAD, "path": "README.md", "line": 1, "isResolved": state["resolved"],
                          "isOutdated": False, "comments": {"nodes": [comment]}}]
                return reply({"data": {"repository": {"pullRequest": {"reviewThreads": {"nodes": nodes}}}}})
            check(variables["thread"] == THREAD, "reply to current pull request only")
            if "addPullRequestReviewThreadReply" in query:
                save(path, state, "reply", body=variables["body"])
            elif "unresolveReviewThread" in query:
                state["resolved"] = False
                save(path, state, "unresolve")
            elif "resolveReviewThread" in query:
                state["resolved"] = True
                save(path, state, "resolve")
            else:
                fixture_error("unrecognized GraphQL mutation")
            return reply({"data": {"fixture": {"id": THREAD}}})
        check(f"repos/{{owner}}/{{repo}}/pulls/{NUMBER}/files?per_page=30&page=1" in args,
              "exact file endpoint")
        return reply([{"filename": "README.md", "status": "modified", "additions": 1, "deletions": 1,
                       "patch": "@@ -1 +1 @@\n-Previous\n+Updated"}])

    check(family == "pr", "unexpected gh command")
    command = args[1]
    if command == "list":
        check(set(flag(args, "--json").split(",")) == EXPECTED_FIELDS, "PR list JSON contract")
        check("--state=all" in args and "--limit=20" in args, "bounded PR list")
        head = flag(args, "--head")
        if head != BRANCH:
            return reply([])
        # GitHub can return another contributor's fork with exactly the same branch name.
        fork = pr_record(state, number=91)
        fork["isCrossRepository"] = True
        fork["title"] = "Wrong repository"
        return reply([fork, *([pr] if pr else [])])
    if command == "create":
        check(pr is None or pr["state"] != "OPEN", "attempted duplicate PR")
        check(flag(args, "--base") == BASE and flag(args, "--head") == BRANCH, "PR creation refs")
        check("--body-file=-" in args and "--draft" in args, "draft and stdin body")
        title = flag(args, "--title")
        body = sys.stdin.read()
        pr = pr_record(state)
        pr.update(title=title, isDraft=True, mergeStateStatus="DRAFT")
        state["pr"] = pr
        save(path, state, "create", title=title, body=body)
        print(URL)
        return
    check(pr is not None and str(NUMBER) in args, "PR number must be for current branch")
    if command == "view":
        check(flag(args, "--json") == "comments,reviews", "discussion projection")
        return reply({
            "comments": [{"id": "IC_fixture", "author": {"login": "reviewer"}, "body": "Looks good",
                          "createdAt": "2026-12-10T00:00:00Z", "url": URL + "#issuecomment-1"}],
            "reviews": [{"author": {"login": "reviewer"}, "body": "Test on SSH",
                         "state": "APPROVED", "submittedAt": "2026-12-10T00:00:00Z"}],
        })
    if command == "comment":
        check(flag(args, "--body-file") == "-", "comment must use stdin")
        save(path, state, "comment", body=sys.stdin.read())
        return
    if command == "ready":
        pr["isDraft"] = "--undo" in args
        pr["mergeStateStatus"] = "DRAFT" if pr["isDraft"] else "BLOCKED"
        save(path, state, "draft" if pr["isDraft"] else "ready")
        return
    if command in ("close", "reopen"):
        pr["state"] = "CLOSED" if command == "close" else "OPEN"
        save(path, state, command)
        return
    if command == "merge":
        check("--squash" in args and "--admin" not in args and "--delete-branch" not in args,
              "protected merge flags")
        check(flag(args, "--match-head-commit") == pr["headRefOid"], "merge must bind displayed SHA")
        if pr["mergeStateStatus"] == "BLOCKED" and "--auto" not in args:
            fixture_error("GraphQL: Base branch requires a required check to pass before merging")
        if "--auto" in args:
            pr["autoMergeRequest"] = {"enabledAt": "2026-12-10T00:00:00Z"}
        else:
            pr["state"] = "MERGED"
        save(path, state, "autoMerge" if "--auto" in args else "merge")
        return
    fixture_error("unknown fake gh command")


def pr_record(state, number=NUMBER):
    return {
        "number": number, "title": "Fixture", "url": f"https://github.com/{REPO}/pull/{number}",
        "state": "OPEN", "isDraft": False, "reviewDecision": "APPROVED", "headRefName": BRANCH,
        "baseRefName": BASE, "mergeStateStatus": "BLOCKED", "autoMergeRequest": None,
        "headRefOid": state["head"], "isCrossRepository": False,
        "statusCheckRollup": [{
            "__typename": "CheckRun", "name": "tests", "workflowName": "CI",
            "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": CHECK,
        }],
    }


if __name__ == "__main__":
    run()
