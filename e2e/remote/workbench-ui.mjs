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
  const workspace = () => page.getByRole("main");
  const button = (label) =>
    workspace().getByRole("button", { name: label, exact: true });
  const sidebar = () => role("complementary", "Remote");
  const selectHost = async (label) => {
    await sidebar()
      .getByRole("button", { name: new RegExp(`^${label}(?: |$)`) })
      .click();
  };
  const remoteAction = async (label) => {
    await button("Remote actions").click();
    await role("menuitem", label).click();
  };
  const previewAction = async (label) => {
    await button("Actions for port 5173").click();
    await role("menuitem", label).click();
  };
  const capture = async (name) => {
    const dir = process.env.REMOTE_CAPTURE_DIR;
    if (!dir) return;
    mkdirSync(dir, { recursive: true });
    await page.screenshot({ path: join(dir, `${name}.png`) });
  };
  await page.goto(`${base}?mock=full`);
  await role("button", "Remote").waitFor();
  await page.evaluate(() => {
    const tauri = window.__TAURI_INTERNALS__;
    const defaultInvoke = tauri.invoke.bind(tauri);
    const fixtures = {
      hosts: [{ id: "desktop", label: "Build desktop", alias: "desktop" }],
      workspaces: [],
      tunnels: [],
      calls: [],
      conflict: false,
      preparedPages: [],
      shownPreviews: [],
      previewDelay: 0,
    };
    window.remoteFixtures = fixtures;
    const checkout = (id, path) => ({
      id: `${id}-checkout`,
      hostId: id,
      checkout: {
        path,
        gitCommonDir: `${path}/.git`,
        branch: "main",
        head: "ae1201",
      },
    });
    fixtures.workspaces.push(checkout("desktop", "/home/dev/web"));
    const version = (id, path, content, revision = `${id}-revision`) => ({
      path,
      revision,
      content,
    });
    tauri.invoke = async (command, args, ...other) => {
      if (command === "browser_page_show") {
        const prepared = fixtures.preparedPages.find(
          (item) => item.id === args.page,
        );
        if (prepared) {
          fixtures.shownPreviews.push(prepared.id);
          return {
            status: "running",
            page: prepared.id,
            url: prepared.url,
            title: prepared.title,
            loading: false,
            error: null,
            detached: false,
            canGoBack: false,
            canGoForward: false,
          };
        }
      }
      if (!command.startsWith("remote_"))
        return defaultInvoke(command, args, ...other);
      fixtures.calls.push([command, { ...args, onOutput: undefined }]);
      switch (command) {
        case "remote_hosts":
          return fixtures.hosts.slice();
        case "remote_host_save": {
          const host = { id: args.alias, label: args.label, alias: args.alias };
          fixtures.hosts.push(host);
          return host;
        }
        case "remote_host_probe": {
          if (args.id === "desktop" && fixtures.desktopOffline)
            throw "Host did not respond";
          return null;
        }
        case "remote_checkouts":
          return fixtures.workspaces.slice();
        case "remote_checkout_open": {
          const record = checkout(args.hostId, args.path);
          fixtures.workspaces.push(record);
          return record;
        }
        case "remote_files":
          return [{ name: "app.ts", path: "app.ts", kind: "file" }];
        case "remote_read":
          return version(
            args.id,
            args.path,
            fixtures.conflict && args.id === "desktop-checkout"
              ? 'const origin = "external";'
              : `const origin = "${args.id}";`,
          );
        case "remote_save": {
          if (fixtures.conflict && args.id === "desktop-checkout") {
            throw "File changed on the remote host. Reload it before saving.";
          }
          return version(args.id, args.path, args.content, "saved");
        }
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
        case "remote_create_worktree": {
          const origin = fixtures.workspaces.find(
            (item) => item.id === args.id,
          );
          if (!origin) throw "Checkout not found";
          const record = checkout(origin.hostId, args.path);
          record.id = `${origin.hostId}-${args.branch}`;
          record.checkout.branch = args.branch;
          fixtures.workspaces.push(record);
          return record;
        }
        case "remote_worktrees":
          return [
            {
              path: "/home/dev/web",
              branch: "main",
              head: "ae1201",
              bare: false,
              locked: false,
              prunable: false,
            },
          ];
        case "remote_terminal_open": {
          args.onOutput.onmessage({
            kind: "data",
            seq: 1,
            bytes: [...new TextEncoder().encode("REMOTE READY\r\n$ ")],
          });
          await new Promise((resolve) => setTimeout(resolve, 180));
          return `${args.id}-tty`;
        }
        case "remote_terminal_ack":
        case "remote_terminal_write":
        case "remote_terminal_resize":
        case "remote_terminal_close":
          return null;
        case "remote_preview_start": {
          const existing = fixtures.tunnels.find(
            (item) =>
              item.hostId === args.hostId &&
              item.remotePort === args.remotePort,
          );
          if (existing?.state === "ready") return structuredClone(existing);
          if (existing)
            fixtures.tunnels = fixtures.tunnels.filter(
              (item) => item !== existing,
            );
          const localPort =
            args.hostId === "desktop" ? (existing ? 35173 : 15173) : 25173;
          const preview = {
            id: `${args.hostId}-tunnel${existing ? "-retry" : ""}`,
            hostId: args.hostId,
            remotePort: args.remotePort,
            localPort,
            url: `http://127.0.0.1:${localPort}`,
            state: "ready",
            detail: null,
          };
          fixtures.tunnels.push(preview);
          return structuredClone(preview);
        }
        case "remote_previews":
          return fixtures.tunnels.map((item) => ({ ...item }));
        case "remote_preview_open": {
          const tunnel = fixtures.tunnels.find((item) => item.id === args.id);
          const selected = fixtures.workspaces.find(
            (item) => item.id === args.checkoutId,
          );
          if (
            !tunnel ||
            tunnel.hostId !== selected?.hostId ||
            tunnel.state !== "ready"
          )
            throw "Not a ready preview for this checkout";
          if (fixtures.previewDelay > 0) {
            const delay = fixtures.previewDelay;
            fixtures.previewDelay = 0;
            await new Promise((resolve) => setTimeout(resolve, delay));
          }
          const prepared = {
            id: 1000 + fixtures.preparedPages.length,
            owner: {
              kind: "workspace",
              worktreePath: `lynx-remote:${args.checkoutId}`,
            },
            url: tunnel.url,
            title: "",
            loading: false,
            detached: false,
            agent: null,
            agentPage: false,
            holder: "person",
          };
          fixtures.preparedPages.push(prepared);
          return prepared;
        }
        case "remote_preview_open_external":
          return null;
        case "remote_preview_stop": {
          fixtures.tunnels = fixtures.tunnels.filter(
            (item) => item.id !== args.id,
          );
          return null;
        }
        default:
          throw `Unexpected remote IPC: ${command}`;
      }
    };
  });

  assert.deepEqual(await page.evaluate(() => window.remoteFixtures.calls), []);
  await role("button", "Remote").click();
  await role("heading", "Remote").waitFor();
  await remoteAction("Check connection");
  await sidebar().getByText("Check passed", { exact: true }).waitFor();
  await button("app.ts").click();
  await page.locator(".cm-content").waitFor();
  assert.equal(await role("combobox", "Host").count(), 0);
  assert.equal(await role("button", "Add host").count(), 1);
  await remoteAction("Forget checkout");
  await role("alertdialog", "Forget this checkout?").waitFor();
  await role("button", "Cancel").click();
  await page.waitForFunction(
    () =>
      document.activeElement?.getAttribute("aria-label") === "Remote actions",
  );
  await page.locator(".cm-content").press("End");
  await page.keyboard.insertText(" // desktop draft");
  await workspace().getByText("Unsaved", { exact: true }).waitFor();

  await button("Remote actions").click();
  assert.equal(
    await role("menuitem", "Forget checkout").getAttribute("aria-disabled"),
    "true",
  );
  assert.equal(
    await role("menuitem", "Forget host").getAttribute("aria-disabled"),
    "true",
  );
  await page.keyboard.press("Escape");
  await sidebar()
    .getByRole("button", { name: "Add host", exact: true })
    .click();
  const hostForm = role("dialog", "Add host");
  await hostForm.getByLabel("Display name").fill("Test server");
  await hostForm.getByLabel("SSH alias").fill("server");
  await hostForm.getByRole("button", { name: "Add host", exact: true }).click();
  await button("Open remote checkout").click();
  const checkoutForm = role("dialog", "Open remote checkout");
  await checkoutForm.getByLabel("Remote path").fill("/home/dev/web");
  await checkoutForm
    .getByRole("button", { name: "Open remote checkout", exact: true })
    .click();
  await button("app.ts").click();
  await page.locator(".cm-content").waitFor();
  assert.match(
    await page.locator(".cm-content").innerText(),
    /server-checkout/,
  );
  await selectHost("Build desktop");
  await page.locator(".cm-content").waitFor();
  assert.match(await page.locator(".cm-content").innerText(), /desktop draft/);
  await capture("01-remote-files");

  await page.evaluate(() => {
    window.remoteFixtures.conflict = true;
  });
  await button("Save file").click();
  await workspace()
    .getByText("The file changed on the remote host. Your draft was kept.")
    .waitFor();
  await button("Compare with remote").click();
  await role("alertdialog", "Replace your unsaved draft?")
    .count()
    .then((count) => assert.equal(count, 0));
  await workspace().getByText("Remote version → your draft").waitFor();
  await capture("02-remote-file-conflict");
  await button("Back to draft").click();
  assert.match(await page.locator(".cm-content").innerText(), /desktop draft/);

  await role("tab", "Git").click();
  await button("Unstaged · M").click();
  await workspace()
    .getByText("-const origin = 'before'", { exact: false })
    .waitFor();
  await capture("03-remote-git");
  await button("New worktree").click();
  const worktreeForm = role("dialog", "New worktree");
  await worktreeForm.getByLabel("New branch").fill("feat/preview");
  await worktreeForm.getByLabel("Remote path").fill("/home/dev/preview");
  await worktreeForm
    .getByRole("button", { name: "Create worktree", exact: true })
    .click();
  await role("combobox", "Choose checkout")
    .getByText("preview", { exact: true })
    .waitFor();
  await role("combobox", "Choose checkout").click();
  await role("option", "/home/dev/web").click();
  assert.ok(
    await page.evaluate(() =>
      window.remoteFixtures.calls.some(
        ([cmd, args]) =>
          cmd === "remote_create_worktree" &&
          args.id === "desktop-checkout" &&
          args.path === "/home/dev/preview" &&
          args.branch === "feat/preview",
      ),
    ),
  );

  await selectHost("Test server");
  await role("tab", "Terminal").click();
  await button("Connect shell").click();
  await page.waitForFunction(() =>
    window.remoteFixtures.calls.some(
      ([cmd, args]) =>
        cmd === "remote_terminal_ack" &&
        args.sessionId === "server-checkout-tty" &&
        args.seq === 1,
    ),
  );
  await selectHost("Build desktop");
  await selectHost("Test server");
  await button("Disconnect shell").waitFor();
  assert.equal(
    await page.evaluate(
      () =>
        window.remoteFixtures.calls.filter(
          ([cmd]) => cmd === "remote_terminal_open",
        ).length,
    ),
    1,
  );
  await page
    .locator(".xterm-helper-textarea")
    .filter({ visible: true })
    .focus();
  await page.keyboard.type("echo lynx");
  await page.waitForFunction(
    () =>
      window.remoteFixtures.calls
        .filter(
          ([cmd, args]) =>
            cmd === "remote_terminal_write" &&
            args.sessionId === "server-checkout-tty",
        )
        .map(([, args]) => args.data)
        .join("") === "echo lynx",
  );
  await capture("04-remote-shell");

  await role("tab", "Previews").click();
  await workspace().getByLabel("Remote port", { exact: true }).fill("5173");
  await button("Forward port").click();
  await workspace()
    .getByText("http://127.0.0.1:25173", { exact: true })
    .waitFor();
  await selectHost("Build desktop");
  await workspace().getByLabel("Remote port", { exact: true }).fill("5173");
  await button("Forward port").click();
  await workspace()
    .getByText("http://127.0.0.1:15173", { exact: true })
    .waitFor();
  await workspace().getByText("Active", { exact: true }).waitFor();
  await capture("05-remote-preview-active");
  await page.evaluate(() => {
    window.remoteFixtures.desktopOffline = true;
    const item = window.remoteFixtures.tunnels.find(
      (preview) => preview.hostId === "desktop",
    );
    item.state = "disconnected";
    item.detail = "SSH was disconnected";
  });
  await remoteAction("Check connection");
  await sidebar().getByText("Check failed", { exact: true }).waitFor();
  await workspace().getByText("Disconnected", { exact: true }).waitFor();
  await page.evaluate(() => {
    window.remoteFixtures.desktopOffline = false;
  });
  await button("Retry tunnel").click();
  await workspace()
    .getByText("http://127.0.0.1:35173", { exact: true })
    .waitFor();
  await selectHost("Test server");
  await workspace()
    .getByText("http://127.0.0.1:25173", { exact: true })
    .waitFor();
  await capture("06-remote-preview-second-host");
  await previewAction("Open in browser");
  await page.waitForFunction(() =>
    window.remoteFixtures.calls.some(
      ([cmd, args]) =>
        cmd === "remote_preview_open_external" &&
        args.id === "server-tunnel" &&
        args.checkoutId === "server-checkout",
    ),
  );
  await selectHost("Build desktop");
  await previewAction("Close tunnel");
  await workspace()
    .getByText("This host has no forwarded ports.", { exact: true })
    .waitFor();
  await selectHost("Test server");
  await workspace()
    .getByText("http://127.0.0.1:25173", { exact: true })
    .waitFor();
  assert.deepEqual(
    await page.evaluate(() =>
      window.remoteFixtures.calls
        .filter(([cmd]) => cmd === "remote_preview_stop")
        .map(([, args]) => args.id),
    ),
    ["desktop-tunnel-retry"],
  );

  // Start with a local page already open, then check that the integrated preview
  // shows the correct URL and never becomes the local workspace's browser page.
  await role("button", "Projects").click();
  await page.evaluate(async () => {
    const { useBrowserStore } = await import("/src/browser/browser-store.ts");
    const browser = useBrowserStore.getState();
    const invoke = window.__TAURI_INTERNALS__.invoke;
    await invoke("browser_open", { url: null });
    await invoke("browser_page_new", {
      worktreePath: "/fixture/local",
      url: "https://local.example/",
    });
    browser.apply(await invoke("browser_state", {}));
    browser.setOpen(true);
  });
  const address = () => role("textbox", "Web address");
  await address().waitFor();
  assert.equal(await address().inputValue(), "https://local.example/");
  await role("button", "Remote").click();
  await role("tab", "Previews").click();
  await page.evaluate(() => {
    window.remoteFixtures.previewDelay = 1600;
  });
  await button("Open in Lynx").click();
  await selectHost("Build desktop");
  await page.waitForFunction(
    () => window.remoteFixtures.preparedPages.length === 1,
  );
  assert.deepEqual(
    await page.evaluate(() => window.remoteFixtures.shownPreviews),
    [],
  );
  assert.equal(await button("Back to previews").count(), 0);
  await selectHost("Test server");
  await button("Open in Lynx").click();
  await button("Back to previews").waitFor();
  assert.equal(await address().inputValue(), "http://127.0.0.1:25173");
  assert.equal(await role("button", "Let the agent use this tab").count(), 0);
  await button("Back to previews").click();
  await button("Forward port").waitFor();

  await page.addScriptTag({
    content: readFileSync(require.resolve("axe-core/axe.min.js"), "utf8"),
  });
  const violations = await workspace().evaluate(async (main) => {
    const { violations } = await window.axe.run(main, {
      runOnly: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"],
    });
    return violations.map(({ id, nodes }) => [
      id,
      nodes.map(({ target }) => target),
    ]);
  });
  assert.deepEqual(violations, []);

  await button("Hide hosts").click();
  await role("combobox", "Host").waitFor();
  assert.equal(await sidebar().count(), 0);
  assert.equal(await role("button", "Add host").count(), 1);
  await role("combobox", "Host").click();
  await role("option", "Build desktop").click();
  await workspace()
    .getByText("This host has no forwarded ports.", { exact: true })
    .waitFor();
  await button("Show hosts").click();
  await sidebar().waitFor();
  assert.equal(await role("combobox", "Host").count(), 0);

  await page.setViewportSize({ width: 860, height: 620 });
  await button("Show hosts").click();
  await sidebar().waitFor();
  await selectHost("Test server");
  await sidebar().waitFor({ state: "hidden" });
  await workspace()
    .getByText("http://127.0.0.1:25173", { exact: true })
    .waitFor();
  await page.setViewportSize({ width: 440, height: 620 });
  assert.ok(
    await workspace()
      .locator("header")
      .first()
      .evaluate((header) => header.scrollWidth <= header.clientWidth),
  );
  await capture("07-remote-compact");
  await page.setViewportSize({ width: 1370, height: 860 });
  await role("button", "Projects").click();
  await page.waitForFunction(
    () =>
      document.querySelector('input[aria-label="Web address"]')?.value ===
      "https://local.example/",
  );
  assert.deepEqual(errors, []);
  console.log(
    "Remote UI smoke: host registration, checkout, isolated drafts, conflict review, Git diff and worktree creation, persistent terminal attachment + early ACK, same-port previews, offline peer, scoped stop, integrated preview routing and return, docked and compact host pickers, menu focus and draft guards, and WCAG smoke passed.",
  );
} finally {
  await browser?.close();
  server.kill();
}
