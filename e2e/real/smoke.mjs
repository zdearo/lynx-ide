/**
 * First checks of ui-smoke.mjs, run against the real app (embedded frontend, real backend, real git)
 * through tauri-driver. Build first: `bun run tauri build --debug --no-bundle`. Run: `bun run e2e:real`.
 * Needs tauri-driver (`cargo install tauri-driver`), WebKitWebDriver and a display.
 */
import { createRequire } from "node:module";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { git, startIsolatedApp } from "./isolated-app.mjs";
import { sleep } from "./webdriver-client.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const application =
  process.env.LYNX_E2E_APP ??
  join(root, "src-tauri", "target", "debug", "lynx-ide");
if (!existsSync(application)) {
  console.error(
    `App not built: ${application}\nRun: bun run tauri build --debug --no-bundle`,
  );
  process.exit(2);
}
const axeSource = readFileSync(
  createRequire(import.meta.url).resolve("axe-core/axe.min.js"),
  "utf8",
);

const results = [];
const check = (name, ok, detail = "") => {
  results.push(ok);
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}${ok ? "" : "  -> " + detail}`);
};

const app = await startIsolatedApp({ application });
const { session: s, dirs } = app;
console.log(`PASS  isolation: ${app.proof.logLine}`);
console.log(`PASS  isolation: database ${app.proof.database}`);

try {
  // Fixtures: Work > Client X > api-server, with two linked worktrees made by real git.
  const repoPath = join(dirs.root, "fixtures", "api-server");
  mkdirSync(repoPath, { recursive: true });
  git(repoPath, "init", "-q", "-b", "main");
  git(repoPath, "commit", "-q", "--allow-empty", "-m", "initial");
  for (const branch of ["feat/auth", "fix/pty"])
    git(
      repoPath,
      "worktree",
      "add",
      "-q",
      "-b",
      branch,
      join(dirs.root, "fixtures", "api-server-worktrees", branch),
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

  await s.clickButton(/^feat\/auth/);
  const nodes = () =>
    s.run("return document.querySelectorAll('[data-team-id]').length");
  // Difference from the mock: a real worktree has no team members until a terminal exists, so the check is the selection.
  await sleep(500);
  check(
    "selecting a worktree selects it",
    (await s.run(
      `return [...document.querySelectorAll('button')].find((b) => /^feat\\/auth/.test((b.getAttribute('aria-label') ?? b.textContent).trim()))?.getAttribute('aria-current')`,
    )) === "true",
  );

  const beforeShell = await nodes();
  await s.press("Control+Shift+T");
  await s
    .waitFor(async () => (await nodes()) > beforeShell, 5000, "a shell node")
    .catch(() => {});
  check(
    "Ctrl+Shift+T adds a shell node to the team",
    (await nodes()) === beforeShell + 1,
    `${beforeShell} -> ${await nodes()}`,
  );

  const sidebar = () =>
    s.run(
      "return document.querySelectorAll('aside[aria-label=\"Projects\"]').length",
    );
  await s.press("Control+Shift+B");
  await sleep(300);
  check("Ctrl+Shift+B hides the sidebar", (await sidebar()) === 0);
  await s.press("Control+Shift+B");
  await sleep(300);

  await s.run(
    `[...document.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'Collapse Work')?.focus()`,
  );
  await s.press("ArrowDown");
  await sleep(150);
  const onClientX = await s.run(
    "return document.activeElement?.textContent ?? ''",
  );
  check(
    "ArrowDown moves from a folder to the folder inside it",
    onClientX.includes("Client X"),
    onClientX,
  );
  await s.press("ArrowDown");
  await sleep(150);
  const onRepo = await s.run(
    "return document.activeElement?.getAttribute('data-project-id')",
  );
  check(
    "and on to the repo inside that folder",
    onRepo === repo.id,
    String(onRepo),
  );

  const overflow = () =>
    s.run("return document.documentElement.scrollWidth - window.innerWidth");
  check(
    "no horizontal overflow",
    (await overflow()) <= 0,
    String(await overflow()),
  );

  const dialogOpen = () =>
    s.run("return document.querySelector('#worktree-name') !== null");
  await s.press("Control+Shift+N");
  await s.waitFor(dialogOpen, 5000, "the new worktree dialog");
  await s.type("feature/payments");
  await s.press("Enter");
  await s.waitFor(
    async () => !(await dialogOpen()),
    5000,
    "the dialog to close",
  );
  const created = await s.waitFor(
    () => s.button(/^feature\/payments/),
    15000,
    "the created worktree",
  );
  check("dialog closes and the created worktree appears", created !== null);
  check(
    "created worktree becomes selected",
    (await s.run(
      `return [...document.querySelectorAll('button')].find((b) => /^feature\\/payments/.test((b.getAttribute('aria-label') ?? b.textContent).trim()))?.getAttribute('aria-current')`,
    )) === "true",
  );
  check(
    "git really has the new worktree",
    git(repoPath, "worktree", "list", "--porcelain").includes(
      "branch refs/heads/feature/payments",
    ),
  );

  await s.rightClick(await s.button(/^fix\/pty/));
  const menuItem = () => s.find("[role=menuitem]", /Remove worktree/);
  check(
    "right-clicking a worktree opens its actions menu",
    (await s.waitFor(menuItem, 3000, "the menu").catch(() => null)) !== null,
  );
  // The menu is already open; the Actions button route is covered by the mock only.
  await s.click(await s.waitFor(menuItem, 3000, "the remove item"));
  await s.clickButton(/^Remove$/);
  await s
    .waitFor(
      async () => !(await s.button(/^fix\/pty/)),
      10000,
      "the worktree to disappear",
    )
    .catch(() => {});
  check(
    "removed worktree disappears from the sidebar",
    (await s.button(/^fix\/pty/)) === null,
  );
  check(
    "git no longer lists the removed worktree",
    !git(repoPath, "worktree", "list", "--porcelain").includes("fix/pty"),
  );

  await s.press("Control+Shift+N");
  await s.waitFor(dialogOpen, 5000, "the new worktree dialog");
  await s.type("bad name");
  await s.press("Enter");
  await s
    .waitFor(
      () => s.run("return document.querySelector('[role=alert]') !== null"),
      8000,
      "the refusal",
    )
    .catch(() => {});
  check(
    "a refused name reopens the dialog with the reason and the typed name",
    (await s.run("return document.querySelector('#worktree-name')?.value")) ===
      "bad name" &&
      (await s.run(
        "return document.querySelectorAll('[role=alert]').length",
      )) === 1,
  );

  await s.run(axeSource);
  await s.run(`window.__axe = null; axe.run(document, { runOnly: ['wcag2a', 'wcag2aa'] }).then((r) => {
    window.__axe = r.violations.map((v) => v.id + ': ' + v.nodes.slice(0, 3).map((n) => n.target.join(' ')).join(' ; '));
  });`);
  const violations = await s.waitFor(
    () => s.run("return window.__axe"),
    20000,
    "axe",
  );
  check(
    "no WCAG A/AA violations",
    violations.length === 0,
    violations.join(" | "),
  );
} catch (error) {
  check(
    "script ran to the end",
    false,
    String(error.stack ?? error).slice(0, 400),
  );
} finally {
  const touched = await app.stop();
  check(
    "the real ~/.lynx, ~/.lynx-dev and ~/.local/share/dev.* were not written",
    touched.length === 0,
    touched.join(", "),
  );
}
const passed = results.filter(Boolean).length;
console.log(`\n${passed}/${results.length} checks passed`);
process.exit(passed === results.length ? 0 : 1);
