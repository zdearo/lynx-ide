/**
 * Exercises the real Workbench frontend with a deterministic mock IPC boundary.
 * CHROME_PATH may point to a headless Chromium executable; REMOTE_CAPTURE_DIR is optional.
 * SSH, tmux and HTTP forwarding are covered separately by the transport tests.
 */
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { chromium } from "playwright-core";

const require = createRequire(import.meta.url);
const chrome = [
  process.env.CHROME_PATH,
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
].find((path) => path && existsSync(path));
assert.ok(chrome, "Set CHROME_PATH to a Chromium executable");

const port = process.env.REMOTE_E2E_PORT ?? "1468";
const base = `http://127.0.0.1:${port}/`;
const server = spawn(
  process.execPath,
  [
    join(dirname(require.resolve("vite/package.json")), "bin/vite.js"),
    "--host",
    "127.0.0.1",
    "--port",
    port,
    "--strictPort",
  ],
  { stdio: "ignore" },
);

let browser;
try {
  for (let attempt = 0; ; attempt++) {
    try {
      if ((await fetch(base)).ok) break;
    } catch {
      // Vite is still starting.
    }
    if (attempt > 70) throw new Error("Vite did not start");
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  browser = await chromium.launch({
    executablePath: chrome,
    args: ["--no-sandbox"],
    headless: true,
  });
  const page = await browser.newPage({
    viewport: { width: 1370, height: 860 },
    colorScheme: "dark",
  });
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const role = (name, label) =>
    page.getByRole(name, { name: label, exact: true });
  const sidebar = () => role("complementary", "Projects");
  const workspace = () => page.getByRole("main");
  const button = (name) =>
    workspace().getByRole("button", { name, exact: true });
  async function capture(name) {
    const dir = process.env.REMOTE_CAPTURE_DIR;
    if (!dir) return;
    mkdirSync(dir, { recursive: true });
    await page.screenshot({ path: join(dir, name + ".png") });
  }

  await page.goto(`${base}?mock=full`);
  await sidebar().locator('[data-project-id="r1"]').waitFor();
  await page.evaluate(async () => {
    const tauri = window.__TAURI_INTERNALS__;
    const original = tauri.invoke.bind(tauri);
    const fixtures = {
      calls: [],
      hosts: [
        { id: "desktop", label: "Build desktop", alias: "desktop" },
        { id: "server", label: "Test server", alias: "server" },
      ],
      workspaces: [],
      resolveBootstrap: null,
      failNext: false,
      conflict: false,
    };
    window.projectFixtures = fixtures;
    const checkout = (id, hostId, path, branch, more = {}) => ({
      id,
      hostId,
      ...more,
      checkout: {
        path,
        branch,
        gitCommonDir: `${path}/.git`,
        gitIdentity: id,
        head: "1".repeat(40),
      },
    });
    tauri.invoke = async (cmd, args, ...rest) => {
      if (!cmd.startsWith("remote_")) return original(cmd, args, ...rest);
      fixtures.calls.push([cmd, { ...args, onOutput: undefined }]);
      switch (cmd) {
        case "remote_hosts":
          return [...fixtures.hosts];
        case "remote_checkouts":
          return [...fixtures.workspaces];
        case "remote_previews":
          return [];
        case "remote_host_probe":
          return null;
        case "remote_project_import": {
          const value = checkout("imported", args.hostId, args.path, "main", {
            scopeId: args.scopeId,
          });
          fixtures.workspaces.push(value);
          return value;
        }
        case "remote_project_clone": {
          const value = checkout(
            "cloned",
            args.hostId,
            "/home/dev/analytics",
            "main",
            { scopeId: args.scopeId },
          );
          fixtures.workspaces.push(value);
          return value;
        }
        case "remote_create_project_worktree": {
          if (fixtures.failNext) {
            fixtures.failNext = false;
            throw "This branch exists only on the notebook.";
          }
          await new Promise((resolve) => {
            fixtures.resolveBootstrap = resolve;
          });
          const value = checkout(
            args.branch,
            args.hostId,
            `/home/dev/${args.branch}`,
            args.branch,
            { linkedRepoId: args.repoId },
          );
          fixtures.workspaces.push(value);
          return value;
        }
        case "remote_files":
          return [{ path: "app.ts", name: "app.ts", kind: "file" }];
        case "remote_read":
          return {
            path: args.path,
            content: `const origin = "${args.id}";`,
            revision: "initial",
          };
        case "remote_save":
          if (fixtures.conflict)
            throw "File changed on the remote host. Reload it before saving.";
          return { path: args.path, content: args.content, revision: "saved" };
        case "remote_git_status":
          return [
            {
              path: "app.ts",
              originalPath: null,
              indexStatus: " ",
              worktreeStatus: "M",
            },
          ];
        case "remote_git_diff":
          return "-const origin = 'before'\n+const origin = 'after'";
        case "remote_worktrees":
          return [];
        case "remote_terminal_open":
          args.onOutput.onmessage({
            kind: "data",
            seq: 1,
            bytes: [...new TextEncoder().encode("REMOTE READY\r\n$ ")],
          });
          return `${args.id}-tty`;
        case "remote_terminal_ack":
        case "remote_terminal_write":
        case "remote_terminal_resize":
        case "remote_terminal_close":
          return null;
        default:
          throw `Unexpected remote command ${cmd}`;
      }
    };
    const { useRemoteStore } = await import("/src/remote/remote-ipc.ts");
    await useRemoteStore.getState().load();
  });

  const addRemoteProject = async (action, host, field, value) => {
    await sidebar()
      .getByRole("button", { name: "Add to workspace", exact: true })
      .click();
    await role("menuitem", "Add project").click();
    await page.getByRole("button", { name: new RegExp(`^${action}`) }).click();
    const form = role("dialog", action);
    await form.getByRole("combobox", { name: "SSH host" }).click();
    await role("option", host).click();
    await form.getByLabel(field, { exact: true }).fill(value);
    await form.getByRole("button", { name: action, exact: true }).click();
    await form.waitFor({ state: "hidden" });
  };

  await addRemoteProject(
    "Open from a remote host",
    "Test server",
    "Remote path",
    "/home/dev/web",
  );
  const imported = sidebar().getByRole("button", { name: /^web SSH/ });
  await imported.click();
  await role("heading", "web").waitFor();
  await button("app.ts").click();
  await page.locator(".cm-content").waitFor();
  assert.match(await page.locator(".cm-content").innerText(), /imported/);
  await page.locator(".cm-content").press("End");
  await page.keyboard.insertText(" // imported draft");
  await workspace().getByText("Unsaved", { exact: true }).waitFor();

  await addRemoteProject(
    "Clone on a remote host",
    "Build desktop",
    "Git URL",
    "https://example.test/repo.git",
  );
  await sidebar()
    .getByRole("button", { name: /^analytics SSH/ })
    .waitFor();
  // A newly imported or cloned checkout does not replace an active draft.
  await role("heading", "web").waitFor();
  assert.match(await page.locator(".cm-content").innerText(), /imported draft/);

  const runWorktree = async (branch) => {
    const localRepo = sidebar().locator('[data-project-id="r1"]');
    await localRepo.hover();
    await localRepo
      .locator("..")
      .getByRole("button", { name: "New worktree", exact: true })
      .click();
    const form = role("dialog", "New worktree");
    await form.getByLabel("Name", { exact: true }).fill(branch);
    await form.getByRole("combobox", { name: "Run on" }).click();
    await role("option", "Build desktop").click();
    await form
      .getByRole("button", { name: "Create worktree", exact: true })
      .click();
    await form.waitFor({ state: "hidden" });
  };

  await runWorktree("remote-ui");
  await sidebar()
    .getByText("Preparing… · Build desktop", { exact: true })
    .waitFor();
  await capture("01-project-preparing");
  await role("heading", "web").waitFor();
  await sidebar()
    .getByRole("button", { name: /^analytics SSH/ })
    .click();
  await role("heading", "analytics").waitFor();
  await page.evaluate(() => window.projectFixtures.resolveBootstrap());
  await sidebar()
    .getByRole("button", { name: /^remote-ui SSH/ })
    .waitFor();
  await role("heading", "analytics").waitFor();

  await page.evaluate(() => {
    window.projectFixtures.failNext = true;
  });
  await runWorktree("unpublished");
  await sidebar()
    .getByText("This branch exists only on the notebook.", { exact: true })
    .waitFor();
  assert.equal(await role("dialog", "New worktree").count(), 0);
  await role("heading", "analytics").waitFor();
  await sidebar().getByRole("button", { name: "Retry", exact: true }).click();
  await sidebar()
    .getByText("Preparing… · Build desktop", { exact: true })
    .waitFor();
  await page.waitForFunction(
    () =>
      window.projectFixtures.calls.filter(
        ([cmd, args]) =>
          cmd === "remote_create_project_worktree" &&
          args.branch === "unpublished",
      ).length === 2,
  );
  await page.evaluate(() => window.projectFixtures.resolveBootstrap());
  await sidebar()
    .getByRole("button", { name: /^unpublished SSH/ })
    .waitFor();

  await sidebar()
    .getByRole("button", { name: /^remote-ui SSH/ })
    .click();
  await role("heading", "remote-ui").waitFor();
  assert.equal(await role("tab", "Previews").count(), 0);
  await button("app.ts").click();
  await page.locator(".cm-content").waitFor();
  assert.match(await page.locator(".cm-content").innerText(), /remote-ui/);
  await capture("02-project-files");
  await role("tab", "Git").click();
  await button("Unstaged · M").click();
  await workspace()
    .getByText("+const origin = 'after'", { exact: false })
    .waitFor();
  await capture("03-project-git");
  await role("tab", "Terminal").click();
  await button("Connect shell").click();
  await page.waitForFunction(() =>
    window.projectFixtures.calls.some(
      ([cmd, args]) =>
        cmd === "remote_terminal_ack" &&
        args.sessionId === "remote-ui-tty" &&
        args.seq === 1,
    ),
  );
  assert.equal(await role("heading", "remote-ui").count(), 1);
  assert.ok(
    await page.evaluate(() =>
      window.projectFixtures.calls.some(
        ([cmd, args]) =>
          cmd === "remote_create_project_worktree" &&
          args.repoId === "r1" &&
          args.hostId === "desktop" &&
          args.base === "origin/main" &&
          args.branch === "remote-ui",
      ),
    ),
  );
  await role("button", "Remote").click();
  await role("heading", "Remote").waitFor();
  assert.equal(await role("tab", "Git").count(), 0);
  assert.equal(await role("tab", "Files").count(), 0);
  assert.equal(await role("combobox", "Choose checkout").count(), 0);
  await role("button", "Projects").click();
  await role("heading", "remote-ui").waitFor();
  await imported.click();
  await page.locator(".cm-content").waitFor();
  assert.match(await page.locator(".cm-content").innerText(), /imported draft/);

  await page.addScriptTag({
    content: readFileSync(require.resolve("axe-core/axe.min.js"), "utf8"),
  });
  const violations = await workspace().evaluate(async (main) => {
    const result = await window.axe.run(main, {
      runOnly: ["wcag2a", "wcag2aa"],
    });
    return result.violations.map(({ id, nodes }) => [
      id,
      nodes.map(({ target }) => target),
    ]);
  });
  assert.deepEqual(violations, []);
  assert.deepEqual(errors, []);
  console.log(
    "Projects remote: import and clone, async worktree + retry, no selection theft, isolated drafts, remote Git and PTY, navigation separation, and axe smoke passed.",
  );
} finally {
  await browser?.close();
  server.kill();
}
