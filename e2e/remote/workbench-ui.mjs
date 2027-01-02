/**
 * Exercises the real Workbench frontend with a deterministic mock IPC boundary.
 * CHROME_PATH may point to a headless Chromium executable; REMOTE_CAPTURE_DIR is optional.
 * SSH, the host PTY daemon and HTTP forwarding are covered separately by the transport tests.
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
  const appMain = () => page.getByRole("main");
  const project = () => sidebar().locator('[data-project-id="r1"]');
  const worktreeKey = "lynx-ssh://11111111-1111-4111-8111-111111111111";
  const readyRow = () =>
    sidebar().getByRole("button", { name: /^feature\/remote-demo SSH/ });
  const terminalButtons = () =>
    appMain()
      .getByRole("group", { name: "Team actions", exact: true })
      .getByRole("button");
  const actions = async () =>
    terminalButtons().evaluateAll((nodes) =>
      nodes.map((node) => node.getAttribute("aria-label")),
    );
  async function capture(name) {
    const dir = process.env.REMOTE_CAPTURE_DIR;
    if (!dir) return;
    mkdirSync(dir, { recursive: true });
    await page.screenshot({ path: join(dir, name + ".png") });
  }

  await page.goto(`${base}?mock=full`);
  await project().waitFor();
  await page.evaluate(async (key) => {
    const tauri = window.__TAURI_INTERNALS__;
    const original = tauri.invoke.bind(tauri);
    const fixtures = {
      calls: [],
      linked: [],
      imported: [],
      pending: null,
      failNext: false,
    };
    window.projectFixtures = fixtures;
    const hosts = [
      { id: "desktop", label: "Build desktop", alias: "desktop" },
      { id: "server", label: "Test server", alias: "server" },
    ];
    const workspace = (
      id,
      hostId,
      branch,
      link = null,
      displayName = null,
      scopeId = null,
    ) => ({
      id,
      hostId,
      linkedRepoId: link,
      displayName,
      scopeId,
      checkout: {
        path: `/ssh/worktrees/${branch}`,
        branch,
        gitIdentity: id,
        gitCommonDir: "/ssh/register/repo.git",
        head: "1".repeat(40),
      },
    });
    const worktree = (entry, primary = false) => ({
      path: `lynx-ssh://${entry.id}`,
      name: entry.displayName ?? entry.checkout.branch,
      branch: entry.checkout.branch,
      head: entry.checkout.head,
      baseRef: null,
      isMain: primary,
      locked: false,
      prunable: false,
      destination: {
        hostId: entry.hostId,
        label: hosts.find((host) => host.id === entry.hostId).label,
        path: entry.checkout.path,
      },
    });
    const projectId = (entry) => `lynx-ssh-project:${entry.id}`;
    tauri.invoke = async (cmd, args, ...rest) => {
      if (cmd === "create_terminal") fixtures.calls.push([cmd, { ...args }]);
      if (cmd === "list_repos") {
        const local = await original(cmd, args, ...rest);
        return [
          ...local,
          ...fixtures.imported.map((entry) => ({
            id: projectId(entry),
            path: `lynx-ssh://${entry.id}`,
            name: entry.displayName,
            folderId: entry.scopeId,
            linkedRootId: null,
            missing: false,
          })),
        ];
      }
      if (cmd === "list_worktrees") {
        const entry = fixtures.imported.find(
          (entry) => projectId(entry) === args.repoId,
        );
        if (entry) return [worktree(entry, true)];
        const local = await original(cmd, args, ...rest);
        return [
          ...local,
          ...fixtures.linked
            .filter((entry) => entry.linkedRepoId === args.repoId)
            .map((entry) => worktree(entry)),
        ];
      }
      if (!cmd.startsWith("remote_")) return original(cmd, args, ...rest);
      fixtures.calls.push([cmd, { ...args }]);
      switch (cmd) {
        case "remote_hosts":
          return [...hosts];
        case "remote_checkouts":
          return [...fixtures.linked, ...fixtures.imported];
        case "remote_previews":
          return [];
        case "remote_host_probe":
          return null;
        case "remote_project_import":
        case "remote_project_clone": {
          const entry = workspace(
            cmd === "remote_project_import"
              ? "33333333-3333-4333-8333-333333333333"
              : "44444444-4444-4444-8444-444444444444",
            args.hostId,
            "main",
            null,
            cmd === "remote_project_import" ? "Imported web" : "Analytics",
            args.scopeId,
          );
          fixtures.imported.push(entry);
          return entry;
        }
        case "remote_create_project_worktree": {
          if (fixtures.failNext) {
            fixtures.failNext = false;
            throw "This branch exists only on the notebook.";
          }
          await new Promise((resolve) => {
            fixtures.pending = resolve;
          });
          const id =
            args.branch === "feature/remote-demo"
              ? key.split("://")[1]
              : "22222222-2222-4222-8222-222222222222";
          const result = workspace(id, args.hostId, args.branch, args.repoId);
          fixtures.linked.push(result);
          return result;
        }
        default:
          throw `Unexpected remote IPC ${cmd}`;
      }
    };
    const { useRemoteStore } = await import("/src/remote/remote-ipc.ts");
    await useRemoteStore.getState().load();
  }, worktreeKey);

  async function create(branch) {
    await project().hover();
    await project()
      .locator("..")
      .getByRole("button", { name: "New worktree", exact: true })
      .click();
    const dialog = role("dialog", "New worktree");
    await dialog.getByLabel("Name", { exact: true }).fill(branch);
    await dialog
      .getByRole("combobox", { name: "Machine", exact: true })
      .click();
    await role("option", "Build desktop").click();
    await dialog
      .getByRole("button", { name: "Create worktree", exact: true })
      .click();
    await dialog.waitFor({ state: "hidden" });
  }

  const currentLocal = await page
    .locator("[data-terminal-worktree]:not([inert])")
    .getAttribute("data-terminal-worktree");
  assert.ok(currentLocal && !currentLocal.startsWith("lynx-ssh:"));
  await create("feature/remote-demo");
  await sidebar()
    .getByText("Preparing… · Build desktop", { exact: true })
    .waitFor();
  await capture("01-preparing-with-canvas");
  await page.evaluate(() => window.projectFixtures.pending());
  await readyRow().waitFor();
  assert.equal(
    await page
      .locator("[data-terminal-worktree]:not([inert])")
      .getAttribute("data-terminal-worktree"),
    currentLocal,
  );
  const localActions = await actions();
  assert.deepEqual(localActions, ["New terminal", "New note", "Add member"]);
  const parent = project().locator("xpath=../..");
  assert.equal(
    await parent
      .getByRole("button", { name: /^feature\/remote-demo SSH/ })
      .count(),
    1,
  );
  assert.equal(
    await readyRow()
      .getByRole("img", { name: "SSH · Build desktop", exact: true })
      .count(),
    1,
  );
  assert.match((await readyRow().getAttribute("class")) ?? "", /pl-7/);

  await readyRow().click();
  const canvas = page.locator(
    `[data-terminal-worktree="${worktreeKey}"]:not([inert])`,
  );
  await canvas.waitFor();
  await role("heading", "No agents in this worktree yet").waitFor();
  assert.deepEqual(await actions(), localActions);
  assert.equal(await role("tab", "Git").count(), 0);
  assert.equal(await role("tab", "Previews").count(), 0);
  await appMain()
    .getByRole("group", { name: "Team actions" })
    .getByRole("button", { name: "New terminal" })
    .click();
  await page.waitForFunction(
    (key) =>
      window.projectFixtures.calls.some(
        ([cmd, args]) =>
          cmd === "create_terminal" &&
          args.worktreePath === key &&
          args.command === null,
      ),
    worktreeKey,
  );
  await canvas.locator("[data-team-id]").first().waitFor();
  await capture("02-standard-canvas-over-ssh");

  await page.evaluate(() => {
    window.projectFixtures.failNext = true;
  });
  await create("unpublished");
  await sidebar()
    .getByText("This branch exists only on the notebook.", { exact: true })
    .waitFor();
  assert.equal(await role("dialog", "New worktree").count(), 0);
  await canvas.waitFor();
  await sidebar().getByRole("button", { name: "Retry", exact: true }).click();
  await page.waitForFunction(
    () =>
      window.projectFixtures.calls.filter(
        ([cmd, args]) =>
          cmd === "remote_create_project_worktree" &&
          args.branch === "unpublished",
      ).length === 2,
  );
  await page.evaluate(() => window.projectFixtures.pending());
  await sidebar()
    .getByRole("button", { name: /^unpublished SSH/ })
    .waitFor();
  await canvas.waitFor();

  async function addRemote(host, option, fill, submit) {
    await sidebar()
      .getByRole("button", { name: "Add project", exact: true })
      .click();
    const dialog = role("dialog", /Add project|Open folder|Clone repository/);
    await dialog.getByRole("combobox", { name: "Machine" }).click();
    await role("option", host).click();
    await dialog.getByRole("button", { name: option }).click();
    await fill(dialog);
    await dialog.getByRole("button", { name: submit, exact: true }).click();
    await dialog.waitFor({ state: "hidden" });
  }
  await addRemote(
    "Test server",
    /^Open folder/,
    (dialog) => dialog.getByRole("button", { name: "web-app" }).click(),
    "Add project",
  );
  await sidebar().getByText("Imported web", { exact: true }).waitFor();
  await addRemote(
    "Build desktop",
    /^Clone repository/,
    (dialog) =>
      dialog.getByLabel("Git URL").fill("https://example.test/repo.git"),
    "Clone",
  );
  await sidebar().getByText("Analytics", { exact: true }).waitFor();
  await canvas.waitFor();

  await role("button", "Settings").click();
  await page.locator('[data-settings-section="machines"]').click();
  await role("heading", "Machines").waitFor();
  assert.equal(await role("tab", "Git").count(), 0);
  assert.equal(await role("combobox", "Choose checkout").count(), 0);
  await page.keyboard.press("Escape");
  await canvas.waitFor();
  assert.deepEqual(errors, []);
  console.log(
    "Same Projects row and Team canvas, SSH worktree token through the normal terminal command, no selection theft, normal imported project rows, and machine settings passed.",
  );
} finally {
  await browser?.close();
  server.kill();
}
