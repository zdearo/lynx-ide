// Use the embedded debug build and the isolated profile from e2e:real.
import { setTimeout as sleep } from "node:timers/promises";
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, existsSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { git, startIsolatedApp } from "./isolated-app.mjs";

const application =
  process.env.LYNX_E2E_APP ?? resolve("src-tauri/target/debug/lynx-ide");
const app = await startIsolatedApp({ application });
const { session: s, dirs } = app;
console.log("PASS  isolated profile", app.proof.logLine, app.proof.database);
try {
  const path = join(dirs.root, "window-fixture");
  mkdirSync(path);
  writeFileSync(join(path, "window.txt"), "lynx-editor-fixture");
  git(path, "init", "-q", "-b", "main");
  git(path, "commit", "--allow-empty", "-qm", "initial");
  await s.ipc("add_repo", { path });
  await s.refresh();
  await s.waitFor(() => s.button(/^main/), 15000, "fixture worktree");
  await s.clickButton(/^main/);
  const [main] = await s.handles();
  const { id } = await s.ipc("create_terminal", {
    worktreePath: path,
    command: "exec /bin/bash --noprofile --norc -i",
    cols: 90,
    rows: 24,
    memberId: null,
  });
  await s.waitFor(
    () => s.run("return !!document.querySelector('[data-team-id]')"),
    8000,
    "shell node",
  );
  async function shellPid(file) {
    await s.ipc("write_terminal", {
      id,
      data: `echo $$ > '${join(path, file)}'\r`,
    });
    await s.waitFor(
      () =>
        existsSync(join(path, file)) &&
        readFileSync(join(path, file), "utf8").trim(),
      5000,
      file,
    );
    return readFileSync(join(path, file), "utf8").trim();
  }
  const pid = await shellPid("before");
  assert.match(pid, /^\d+$/);
  const claim = { kind: "worktree", id: path };
  async function moveFromMenu(item) {
    if (!(await s.button(/^main/))) await s.press("Control+Shift+B");
    await sleep(350);
    await s.rightClick(
      await s.waitFor(() => s.button(/^main/), 5000, "worktree row"),
    );
    const menu = (pattern) =>
      s.waitFor(
        () => s.find("[role=menuitem]", pattern),
        5000,
        String(pattern),
      );
    await sleep(250);
    await s.click(await menu(/^Window$/));
    await sleep(300);
    await s.click(await menu(item));
  }
  await s.press("Control+Shift+E");
  const file = await s.waitFor(
    () => s.find('[role="treeitem"]', /window\.txt/),
    8000,
    "file in explorer",
  );
  await s.click(file);
  const editorVisible = () =>
    s.run(
      "return [...document.querySelectorAll('.cm-content')].some(el=>el.innerText.includes('lynx-editor-fixture'))",
    );
  await s.waitFor(editorVisible, 8000, "editor in main");
  await moveFromMenu(/^Open in new window$/);
  const secondary = await s.waitFor(
    async () => (await s.handles()).find((h) => h !== main),
    15000,
    "new native window",
  );
  await s.waitFor(
    async () => {
      const state = await s.ipc("window_snapshot");
      return state.windows.some(
        (w) =>
          w.label !== "main" &&
          w.claims.some((c) => c.kind === claim.kind && c.id === path),
      );
    },
    20000,
    "worktree ownership committed after ready",
  );
  await s.switchWindow(secondary);
  const snapshot = await s.ipc("window_snapshot");
  assert.match(snapshot.label, /^work-/);
  assert.deepEqual(
    snapshot.windows.find((w) => w.label === snapshot.label).claims,
    [claim],
  );
  await s.waitFor(editorVisible, 15000, "editor in secondary");
  assert.equal(await shellPid("during"), pid);
  console.log("PASS  secondary owns worktree and keeps the shell PID");
  await s.switchWindow(main);
  await s.ipc("window_focus", { label: snapshot.label });
  await assert.rejects(
    s.ipc("write_terminal", { id, data: "echo should-never-run\r" }),
    /owner|own|window|lease/i,
  );
  await s.switchWindow(secondary);
  await moveFromMenu(/^Return to main window$/);
  await s.switchWindow(main);
  await s.waitFor(
    async () => (await s.ipc("window_snapshot")).windows.length === 1,
    10000,
    "return to main",
  );
  await s.waitFor(editorVisible, 15000, "editor restored to main");
  assert.equal(await shellPid("after"), pid);
  await s.ipc("close_terminal", { id });
  console.log("PASS  return to main keeps the same shell");
} finally {
  assert.deepEqual(await app.stop(), []);
}
