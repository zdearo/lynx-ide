// Real repositories for the scenarios: git init + git worktree add inside the temporary root.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { git } from "./isolated-app.mjs";

// Work > Client X > api-server (main, feat/auth, fix/pty), the tree the mock's "full" scenario shows.
export async function addApiServer(s, root) {
  const repoPath = join(root, "fixtures", "api-server");
  mkdirSync(repoPath, { recursive: true });
  git(repoPath, "init", "-q", "-b", "main");
  writeFileSync(join(repoPath, "README.md"), "# api-server\n");
  git(repoPath, "add", "README.md");
  git(repoPath, "commit", "-q", "-m", "initial");
  for (const branch of ["feat/auth", "fix/pty"])
    git(
      repoPath,
      "worktree",
      "add",
      "-q",
      "-b",
      branch,
      join(root, "fixtures", "api-server-worktrees", branch),
    );
  const repo = await s.ipc("add_repo", { path: repoPath });
  const work = await s.ipc("create_folder", {
    name: "Work",
    parentId: null,
    sourcePath: null,
  });
  const client = await s.ipc("create_folder", {
    name: "Client X",
    parentId: work.id,
    sourcePath: null,
  });
  await s.ipc("move_repo", { repoId: repo.id, folderId: client.id });
  await s.refresh();
  await s.waitFor(() => s.button(/^feat\/auth/), 15000, "the worktree list");
  return { repo, repoPath };
}
