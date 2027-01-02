// Browser-level split-button and engine recovery checks. All IPC is simulated.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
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

const port = process.env.REMOTE_PREVIEW_E2E_PORT ?? "1472";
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
      // Vite is starting.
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
    viewport: { width: 1280, height: 800 },
    colorScheme: "dark",
  });
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));

  const finds = (role, name) => page.getByRole(role, { name, exact: true });
  const primary = () => finds("button", "Open in Lynx");
  const options = (port = 5173) =>
    finds("button", `Open options for port ${port}`);
  const overflow = (port = 5173) => finds("button", `Actions for port ${port}`);
  const external = () => finds("menuitem", "Open in browser");
  const closeTunnel = () => finds("menuitem", "Close tunnel");
  const returnToPorts = () => finds("button", "Back to previews").click();
  const install = () => finds("button", "Download the engine");
  const update = () => finds("button", "Update the engine");
  const clickPort = async (remotePort) => {
    await finds("textbox", "Remote port").fill(String(remotePort));
    await finds("button", "Forward port").click();
    await options(remotePort).waitFor();
  };
  const select = async (name) => {
    const row = page.getByRole("button", {
      name: new RegExp(`^${name}(?: |$)`),
    });
    if ((await row.getAttribute("aria-expanded")) !== "true") await row.click();
  };
  const setMode = (mode) =>
    page.evaluate((value) => {
      window.previewTest.mode = value;
    }, mode);
  const count = (command) =>
    page.evaluate(
      (name) =>
        window.previewTest.calls.filter(([command]) => command === name).length,
      command,
    );
  const capture = async (file) => {
    const directory = process.env.REMOTE_CAPTURE_DIR;
    if (!directory) return;
    mkdirSync(directory, { recursive: true });
    await page.screenshot({ path: join(directory, file) });
  };

  await page.goto(`${base}?mock=full`);
  await finds("button", "Settings").waitFor();
  await page.evaluate(() => {
    const tauri = window.__TAURI_INTERNALS__;
    const mock = tauri.invoke.bind(tauri);
    const test = {
      calls: [],
      mode: "ready",
      tunnels: [],
      pages: [],
      resolveInstall: null,
      resolveOpen: null,
      resolveStatus: null,
    };
    window.previewTest = test;
    const record = (state) => ({
      state,
      version: state === "missing" ? null : "fixture",
      path: "/mock/engine",
    });
    tauri.invoke = async (command, args, ...rest) => {
      switch (command) {
        case "remote_hosts":
          return [
            { id: "desktop", label: "Build desktop", alias: "desktop" },
            { id: "laptop", label: "Test laptop", alias: "laptop" },
          ];
        case "remote_checkouts":
          return [];
        case "remote_previews":
          return structuredClone(test.tunnels);
        case "remote_preview_start": {
          const localPort = args.hostId === "desktop" ? 15173 : 28080;
          const item = {
            id: `${args.hostId}-tunnel`,
            hostId: args.hostId,
            remotePort: args.remotePort,
            localPort,
            url: `http://127.0.0.1:${localPort}/`,
            detail: null,
            state: "ready",
          };
          test.tunnels.push(item);
          return item;
        }
        case "remote_preview_stop":
          test.calls.push([command, args]);
          test.tunnels = test.tunnels.filter((item) => item.id !== args.id);
          return null;
        case "remote_host_preview_open":
        case "remote_host_preview_open_external": {
          test.calls.push([command, args]);
          const item = test.tunnels.find(
            (entry) => entry.id === args.id && entry.hostId === args.hostId,
          );
          if (!item) throw "No ready tunnel for this host";
          if (command.endsWith("_external")) return null;
          if (["missing", "generic-error", "slow-status"].includes(test.mode)) {
            throw "The engine did not start (fixture)";
          }
          if (test.mode === "slow-open") {
            await new Promise((resolve) => {
              test.resolveOpen = resolve;
            });
          }
          const info = {
            id: 900 + test.pages.length,
            owner: {
              kind: "workspace",
              worktreePath: `lynx-remote-host:${item.hostId}`,
            },
            url: item.url,
            title: "",
            loading: false,
            detached: false,
            agent: null,
            agentPage: false,
            holder: "person",
          };
          test.pages.push(info);
          return info;
        }
        case "browser_page_show": {
          const info = test.pages.find((entry) => entry.id === args.page);
          if (!info) return mock(command, args, ...rest);
          test.calls.push([command, args]);
          if (test.mode === "outdated") {
            throw {
              kind: "browserEngineOutdated",
              message: "Different engine protocol",
            };
          }
          return {
            status: "running",
            page: info.id,
            url: info.url,
            title: "",
            loading: false,
            detached: false,
            error: null,
            canGoBack: false,
            canGoForward: false,
          };
        }
        case "browser_place":
          if (test.pages.some((entry) => entry.id === args.page)) return null;
          return mock(command, args, ...rest);
        case "browser_engine_status":
          test.calls.push([command, args]);
          if (test.mode === "slow-status") {
            return await new Promise((resolve) => {
              test.resolveStatus = resolve;
            });
          }
          return record(test.mode === "missing" ? "missing" : "ready");
        case "browser_engine_install":
          test.calls.push([command, args]);
          await new Promise((resolve) => {
            test.resolveInstall = resolve;
          });
          test.mode = "ready";
          return record("ready");
        default:
          return mock(command, args, ...rest);
      }
    };
  });

  await finds("button", "Settings").click();
  await page.locator('[data-settings-section="machines"]').click();
  await finds("button", "List").click();
  await clickPort(5173);

  const checkSplitBounds = async () => {
    const [action, menu, rowMenu] = await Promise.all([
      primary().boundingBox(),
      options().boundingBox(),
      overflow().boundingBox(),
    ]);
    assert.ok(action && menu && rowMenu);
    assert.equal(action.y, menu.y);
    assert.equal(action.height, menu.height);
    assert.ok(
      Math.abs(action.x + action.width - menu.x) < 1,
      "split buttons touch",
    );
    assert.ok(
      rowMenu.x > menu.x + menu.width,
      "close menu is intentionally separate",
    );
  };
  await checkSplitBounds();
  await capture("preview-split.png");
  await options().focus();
  await page.keyboard.press("Enter");
  await external().waitFor();
  assert.equal(await closeTunnel().count(), 0);
  await capture("preview-split-menu.png");
  await page.keyboard.press("Escape");
  await external().waitFor({ state: "hidden" });
  assert.ok(await options().evaluate((el) => document.activeElement === el));

  await primary().click();
  await finds("button", "Back to previews").waitFor();
  assert.equal(await count("remote_host_preview_open"), 1);
  assert.equal(await count("remote_host_preview_open_external"), 0);
  await returnToPorts();
  await options().focus();
  await page.keyboard.press("ArrowDown");
  await external().waitFor();
  await external().press("Enter");
  await page.waitForFunction(() =>
    window.previewTest.calls.some(
      ([command]) => command === "remote_host_preview_open_external",
    ),
  );
  assert.equal(await count("remote_host_preview_open_external"), 1);
  assert.equal(await count("remote_host_preview_open"), 1);
  await primary().waitFor();
  await external().waitFor({ state: "hidden" });

  await overflow().click();
  await closeTunnel().waitFor();
  assert.equal(await external().count(), 0);
  await page.keyboard.press("Escape");
  await closeTunnel().waitFor({ state: "hidden" });

  await setMode("missing");
  await primary().click();
  await install().waitFor();
  assert.equal(await count("remote_host_preview_open_external"), 1);
  assert.equal(await count("browser_engine_install"), 0);
  await capture("preview-engine-missing.png");
  await install().click();
  await page.getByRole("progressbar").waitFor();
  await options().waitFor();
  assert.equal(await primary().isDisabled(), true);
  const installations = () =>
    page.evaluate(() =>
      window.previewTest.calls.flatMap(([name, args]) =>
        name === "browser_engine_install" ? [args.force] : [],
      ),
    );
  assert.deepEqual(await installations(), [false]);
  const internalAttempts = await count("remote_host_preview_open");
  await page.evaluate(() => window.previewTest.resolveInstall());
  await page.getByRole("progressbar").waitFor({ state: "hidden" });
  await install().waitFor({ state: "hidden" });
  assert.equal(await count("remote_host_preview_open"), internalAttempts);
  assert.equal(await count("remote_host_preview_open_external"), 1);

  await setMode("outdated");
  await primary().click();
  await update().waitFor();
  await update().click();
  await page.getByRole("progressbar").waitFor();
  assert.deepEqual(await installations(), [false, true]);
  await page.evaluate(() => window.previewTest.resolveInstall());
  await page.getByRole("progressbar").waitFor({ state: "hidden" });
  await update().waitFor({ state: "hidden" });

  await setMode("generic-error");
  await primary().click();
  await page
    .getByRole("alert")
    .filter({ hasText: "The engine did not start (fixture)" })
    .waitFor();
  assert.equal(await install().count(), 0);
  assert.equal(await update().count(), 0);

  await setMode("slow-status");
  await primary().click();
  await page.waitForFunction(() => !!window.previewTest.resolveStatus);
  await select("Test laptop");
  await clickPort(8080);
  await page.evaluate(() =>
    window.previewTest.resolveStatus({
      state: "missing",
      version: null,
      path: "/mock/engine",
    }),
  );
  assert.equal(await install().count(), 0);
  assert.ok(await options(8080).isEnabled());
  await select("Build desktop");
  await setMode("slow-open");
  await primary().click();
  await page.waitForFunction(() => !!window.previewTest.resolveOpen);
  const shows = await count("browser_page_show");
  await select("Test laptop");
  await page.evaluate(() => window.previewTest.resolveOpen());
  await page.waitForFunction(() => window.previewTest.pages.length === 3);
  assert.equal(await count("browser_page_show"), shows);
  assert.equal(await count("remote_host_preview_open_external"), 1);
  await options(8080).waitFor();

  await select("Build desktop");
  await setMode("ready");
  const hideHosts = finds("button", "Hide hosts");
  if (await hideHosts.isVisible()) await hideHosts.click();
  await page.setViewportSize({ width: 360, height: 700 });
  await checkSplitBounds();
  const panel = finds("region", "Previews");
  assert.ok(await panel.evaluate((el) => el.scrollWidth <= el.clientWidth + 1));
  await capture("preview-split-narrow.png");
  await overflow().click();
  await closeTunnel().click();
  await options().waitFor({ state: "hidden" });
  assert.deepEqual(errors, []);
  console.log(
    "Preview opener: split layout, explicit routes, keyboard menu, installer recovery, and stale requests passed",
  );
} finally {
  await browser?.close();
  server.kill();
}
