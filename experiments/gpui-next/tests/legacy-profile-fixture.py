#!/usr/bin/env python3
"""Create an isolated Lynx Desktop-schema profile for GPUI demos and import QA.

The command always creates a new temporary directory, never edits an existing
profile, and records several real local Git worktrees inside that directory.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess
import tempfile


def invoke_git(repo: Path, *args: str) -> str:
    env = {
        key: val
        for key, val in os.environ.items()
        if not key.startswith("GIT_")
    }
    env.update(
        GIT_CONFIG_NOSYSTEM="1",
        GIT_CONFIG_GLOBAL=os.devnull,
        GIT_TERMINAL_PROMPT="0",
    )
    return subprocess.run(
        [
            "git", "-c", "user.name=Lynx Fixture",
            "-c", "user.email=lynx@example.invalid",
            "-c", "commit.gpgSign=false", *args,
        ],
        env=env,
        cwd=repo,
        text=True,
        capture_output=True,
        check=True,
        timeout=10,
    ).stdout.strip()


def repository(folder: Path, title: str) -> None:
    folder.mkdir(parents=True)
    invoke_git(folder, "init", "--quiet")
    invoke_git(folder, "symbolic-ref", "HEAD", "refs/heads/main")
    (folder / "README.md").write_text(
        f"# {title}\n\nAn isolated project created for a Lynx demo.\n",
        encoding="utf-8",
    )
    source = folder / "src"
    source.mkdir()
    (source / "review.rs").write_text(
        'pub fn gate() -> &\'static str { "pending" }\n', encoding="utf-8"
    )
    invoke_git(folder, "add", "README.md", "src")
    invoke_git(folder, "commit", "--quiet", "-m", "Seed review fixture")


def desktop_schema(conn: sqlite3.Connection) -> int:
    root = Path(__file__).resolve().parents[3]
    src = (root / "src-tauri/src/persistence/schema_migrations.rs").read_text(
        encoding="utf-8"
    )
    literals = src.split("const MIGRATIONS: &[&str] = &[", 1)[1].split("\n];", 1)[0]
    conn.execute("PRAGMA foreign_keys=ON")
    conn.execute("PRAGMA journal_mode=WAL")
    version = 0
    for match in re.finditer(r'//[^\n]*|"(?:[^"\\]|\\.)*"', literals, re.DOTALL):
        literal = match.group()
        if literal.startswith("//"):
            continue
        sql = json.loads(literal.replace("\n", "\\n").replace("\t", "\\t"))
        conn.executescript(sql)
        version += 1
        conn.execute(f"PRAGMA user_version={version}")
    return version


def create(parent: Path | None) -> dict[str, object]:
    root = Path(tempfile.mkdtemp(prefix="lynx-gpui-legacy-", dir=parent)).resolve()
    entries = (
        ("lynx", "Lynx Workbench", "work"),
        ("payments", "Payments Lab", "work"),
        ("notes", "Notes Playground", "personal"),
    )
    repos = {}
    worktrees = {}
    for project, title, _ in entries:
        repo = root / "projects" / project
        repository(repo, title)
        repos[project] = repo
    active_repo = repos["lynx"]
    for branch in ("fix/canvas-input", "feat/review-inbox", "docs/architecture"):
        checkout = root / "worktrees" / branch.replace("/", "-")
        checkout.parent.mkdir(parents=True, exist_ok=True)
        invoke_git(active_repo, "worktree", "add", "--quiet", "-b", branch, str(checkout))
        worktrees[branch] = checkout
    active = worktrees["fix/canvas-input"]
    (active / "src/review.rs").write_text(
        'pub fn gate() -> &\'static str { "approved" }\n', encoding="utf-8"
    )
    (active / "CHECKLIST.md").write_text(
        "# Review\n\n- [x] Reproduce UI lag\n- [ ] Validate cold start\n", encoding="utf-8"
    )
    profile = root / "app.db"
    with sqlite3.connect(profile) as db:
        version = desktop_schema(db)
        db.executemany(
            "INSERT INTO folders (id,name,created_at) VALUES (?,?,?)",
            (("work", "Work", 1), ("personal", "Personal", 2)),
        )
        db.executemany(
            "INSERT INTO repos (id,name,path,folder_id,created_at) VALUES (?,?,?,?,?)",
            ((project, title, str(repos[project]), group, index)
             for index, (project, title, group) in enumerate(entries, 1)),
        )
        db.executemany(
            "INSERT INTO worktree_meta (path,base_ref,created_at) VALUES (?, 'main',?)",
            ((str(path), index) for index, path in enumerate(worktrees.values(), 1)),
        )
        db.executemany(
            """INSERT INTO team_members
                (id,worktree,kind,role,harness,parent_id,orchestrator,task_state)
                VALUES (?,?,'agent',?,?,?,?,?)""",
            (
                ("lead", str(active), "Lead", "codex", None, 1, None),
                ("tester", str(active), "Tester", "claude", "lead", 0, "done"),
                ("reviewer", str(active), "Reviewer", "codex", "lead", 0, "pending"),
            ),
        )
        db.executemany(
            "INSERT INTO team_notes (worktree,name,content) VALUES (?,?,?)",
            (
                (str(active), "Review brief", (
                    "# Canvas input latency\n\n"
                    "Validate reopen and keyboard focus during terminal output.\n\n"
                    "- [x] Save a reproducible fixture\n"
                    "- [ ] Confirm 100-terminal behavior on a physical GPU\n"
                )),
                (str(active), "Safety checks", (
                    "# Review gates\n\n"
                    "Inspect the staged and working versions separately. "
                    "Do not publish changes as a side effect of review.\n"
                )),
            ),
        )
    db.close()
    return {
        "profile": str(profile),
        "fixture_root": str(root),
        "worktree": str(active),
        "schema": version,
        "projects": len(repos),
        "extra_worktrees": len(worktrees),
    }


def main() -> None:
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument(
        "--parent",
        type=Path,
        help="Existing folder in which to create a new private fixture directory.",
    )
    options = args.parse_args()
    print(json.dumps(create(options.parent), indent=2))


if __name__ == "__main__":
    main()
