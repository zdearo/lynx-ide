// Exercise Remote's machine tools against a fake IPC host registry with no checkouts.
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

const port = process.env.REMOTE_HOST_E2E_PORT ?? "1469";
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
  page.setDefaultTimeout(30000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));

  const exact = (role, name) => page.getByRole(role, { name, exact: true });
  const root = () => page.getByRole("main");
  const button = (name) => root().getByRole("button", { name, exact: true });
  const selectHost = (name) =>
    exact("complementary", "Remote")
      .getByRole("button", { name: new RegExp(`^${name}(?: |$)`) })
      .click();
  const tab = (name) => exact("tab", name).click();
  const terminal = () => exact("tabpanel", "Terminal").locator(".xterm");
  const expectUnclutteredShell = async () => {
    await terminal().waitFor();
    await button("Connect").waitFor({ state: "hidden" });
    assert.equal(await button("Reconnect shell").count(), 0);
    assert.equal(await button("Disconnect shell").count(), 0);
    assert.equal(
      await root().getByText("Shell attached", { exact: true }).count(),
      0,
    );
    const panel = await exact("tabpanel", "Terminal").boundingBox();
    const shell = await terminal().boundingBox();
    assert.ok(shell.y - panel.y <= 12, "no empty terminal toolbar");
  };
  const expectPreviewWidth = async (child) => {
    const panel = exact("tabpanel", "Previews");
    await panel.waitFor();
    await child.waitFor();
    const bounds = await panel.boundingBox();
    const box = await child.boundingBox();
    const gap = bounds.x + bounds.width - (box.x + box.width);
    assert.ok(
      gap >= 0 && gap <= 32,
      `Preview controls stop ${gap}px from the right edge`,
    );
    assert.ok(
      await panel.evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
    );
  };
  const capture = async (name) => {
    const directory = process.env.REMOTE_CAPTURE_DIR;
    if (directory) {
      mkdirSync(directory, { recursive: true });
      await page.screenshot({ path: join(directory, name) });
    }
  };

  await page.goto(`${base}?mock=full`);
  await exact("button", "Remote").waitFor();
  await page.evaluate(() => {
    const tauri = window.__TAURI_INTERNALS__;
    const invoke = tauri.invoke.bind(tauri);
    const tests = {
      calls: [],
      hosts: [
        { id: "desktop", label: "Build desktop", alias: "desktop" },
        { id: "laptop", label: "Test laptop", alias: "laptop" },
      ],
      tunnels: [],
      pages: [],
      placements: [],
      shellChannels: {},
      shellAttempts: {},
      failNextWrite: false,
      holdReconnect: false,
      browserCalls: [],
      manualReady: false,
      installedTools: false,
      needsRetry: true,
      sudoReady: false,
      setupChannel: null,
    };
    window.hostTools = tests;
    tauri.invoke = async (command, args, ...rest) => {
      if (
        ["browser_page_show", "browser_navigate", "browser_reload"].includes(
          command,
        )
      ) {
        tests.browserCalls.push(command);
      }
      if (
        command === "browser_place" &&
        tests.pages.some((page) => page.id === args.page)
      ) {
        tests.placements.push(args);
        return null;
      }
      if (command === "browser_page_show") {
        const preview = tests.pages.find((item) => item.id === args.page);
        if (preview) {
          return {
            status: "running",
            page: preview.id,
            url: preview.url,
            title: "",
            loading: false,
            detached: false,
            error: null,
            canGoBack: false,
            canGoForward: false,
          };
        }
      }
      if (!command.startsWith("remote_")) return invoke(command, args, ...rest);
      if (command === "remote_machine_check") {
        const tools = await tauri.invoke("remote_host_setup_check", args);
        return {
          ssh: "ready",
          detail: null,
          fingerprint: null,
          tools,
          agents: [],
          ghSignedIn: true,
          health: null,
        };
      }
      const payload = { ...args };
      delete payload.onOutput;
      tests.calls.push([command, payload]);
      switch (command) {
        case "remote_hosts":
          return structuredClone(tests.hosts);
        case "remote_checkouts":
          return [];
        case "remote_ssh_hosts":
        case "remote_accounts_local":
        case "remote_host_sessions":
          return [];
        case "remote_host_folders":
          return { path: "/home/dev", git: false, folders: [] };
        case "remote_host_probe":
          return null;
        case "remote_host_terminal_open":
          if (!tests.hosts.some((host) => host.id === args.hostId)) {
            throw "Host not found";
          }
          tests.shellChannels[args.hostId] = args.onOutput;
          tests.shellAttempts[args.hostId] =
            (tests.shellAttempts[args.hostId] ?? 0) + 1;
          args.onOutput.onmessage({
            kind: "data",
            seq: 1,
            bytes: [...new TextEncoder().encode("$ ")],
          });
          return `${args.hostId}-machine-shell-${tests.shellAttempts[args.hostId]}`;
        case "remote_terminal_write":
          if (tests.failNextWrite) {
            tests.failNextWrite = false;
            throw "Test SSH write failed";
          }
          return null;
        case "remote_terminal_ack":
        case "remote_terminal_resize":
        case "remote_terminal_close":
          return null;
        case "remote_host_setup_check":
        case "remote_host_setup_install": {
          const ready = {
            git: "ready",
            gh: "ready",
            manager: "apt",
            privilege: "sudo",
            result: "checked",
          };
          if (args.alias === "debian-manual") {
            return {
              ...ready,
              privilege: "manual",
              gh: tests.manualReady ? "ready" : "missing",
            };
          }
          if (args.alias === "fedora-sudo") {
            return {
              ...ready,
              manager: "dnf",
              privilege: "sudoPrompt",
              gh: tests.sudoReady ? "ready" : "missing",
            };
          }
          if (args.alias === "debian-dev") {
            if (command.endsWith("_install")) {
              if (JSON.stringify(args.packages) !== '["git","gh"]')
                throw "Unexpected package list";
              if (tests.needsRetry) {
                tests.needsRetry = false;
                return {
                  ...ready,
                  gh: "missing",
                  git: "outdated",
                  result: "installFailed",
                };
              }
              tests.installedTools = true;
            }
            return {
              ...ready,
              gh: tests.installedTools ? "ready" : "missing",
              git: tests.installedTools ? "ready" : "outdated",
            };
          }
          return ready;
        }
        case "remote_host_setup_open_install":
          if (
            args.alias !== "fedora-sudo" ||
            JSON.stringify(args.packages) !== '["gh"]'
          )
            throw "Wrong sudo install request";
          tests.setupChannel = args.onOutput;
          args.onOutput.onmessage({
            kind: "data",
            seq: 1,
            bytes: [...new TextEncoder().encode("[sudo] password: ")],
          });
          return "setup-session";
        case "remote_host_save": {
          const host = { id: args.alias, label: args.label, alias: args.alias };
          tests.hosts.push(host);
          return host;
        }
        case "remote_host_remove":
          tests.hosts = tests.hosts.filter((host) => host.id !== args.id);
          tests.tunnels = tests.tunnels.filter(
            (item) => item.hostId !== args.id,
          );
          return true;
        case "remote_previews":
          return structuredClone(tests.tunnels);
        case "remote_preview_start": {
          const localPort = args.hostId === "desktop" ? 15173 : 25173;
          const previous = tests.tunnels.find(
            (tunnel) =>
              tunnel.hostId === args.hostId &&
              tunnel.remotePort === args.remotePort,
          );
          const record = {
            id: `${args.hostId}-tunnel`,
            hostId: args.hostId,
            remotePort: args.remotePort,
            localPort,
            url: `http://127.0.0.1:${localPort}/`,
            detail: null,
            state: previous && tests.holdReconnect ? "connecting" : "ready",
          };
          tests.tunnels = tests.tunnels.filter((item) => item.id !== record.id);
          tests.tunnels.push(record);
          return structuredClone(record);
        }
        case "remote_preview_stop":
          tests.tunnels = tests.tunnels.filter((item) => item.id !== args.id);
          return null;
        case "remote_host_preview_open_external":
        case "remote_host_preview_open": {
          const entry = tests.tunnels.find(
            (item) => item.id === args.id && item.hostId === args.hostId,
          );
          if (!entry) throw "Not a ready tunnel for this host";
          if (command.endsWith("_external")) return null;
          const info = {
            id: 1000 + tests.pages.length,
            owner: {
              kind: "workspace",
              worktreePath: `lynx-remote-host:${entry.hostId}`,
            },
            url: entry.url,
            title: "",
            loading: false,
            detached: false,
            agent: null,
            agentPage: false,
            holder: "person",
          };
          tests.pages.push(info);
          return info;
        }
        default:
          throw `Unexpected SSH IPC: ${command}`;
      }
    };
  });

  await exact("button", "Remote").click();
  await exact("tablist", "Remote host tools").waitFor();
  assert.deepEqual(await root().getByRole("tab").allTextContents(), [
    "Machine",
    "Terminal",
    "Previews",
  ]);
  assert.equal(await exact("combobox", "Choose checkout").count(), 0);
  const sidebarStyle = async (name) =>
    exact("complementary", "Remote")
      .getByText(name, { exact: true })
      .evaluate((el) => ({
        size: getComputedStyle(el).fontSize,
        weight: getComputedStyle(el).fontWeight,
        uiSize:
          parseFloat(getComputedStyle(el).getPropertyValue("--text-ui")) *
            parseFloat(getComputedStyle(document.documentElement).fontSize) +
          "px",
      }));
  await tab("Terminal");
  const selectedStyle = await sidebarStyle("Build desktop");
  assert.deepEqual(selectedStyle, await sidebarStyle("Test laptop"));
  assert.equal(selectedStyle.weight, "500");
  // Browsers round the computed size differently.
  assert.ok(
    Math.abs(
      parseFloat(selectedStyle.size) - parseFloat(selectedStyle.uiSize),
    ) < 0.01,
  );
  const intro = root().getByText("Open an SSH shell on this host.", {
    exact: true,
  });
  await intro.waitFor();
  const introBounds = await intro.boundingBox();
  const connectBounds = await button("Connect").boundingBox();
  const terminalBounds = await exact("tabpanel", "Terminal").boundingBox();
  assert.ok(introBounds.y < connectBounds.y, "message above Connect");
  assert.ok(
    Math.abs(
      connectBounds.x +
        connectBounds.width / 2 -
        (terminalBounds.x + terminalBounds.width / 2),
    ) < 3,
    "Connect is centered",
  );
  await capture("00-machine-terminal-connect.png");

  await button("Connect").click();
  await expectUnclutteredShell();
  await capture("01-machine-terminal.png");
  await selectHost("Test laptop");
  await tab("Terminal");
  await button("Connect").click();
  await expectUnclutteredShell();
  await page.keyboard.type("pwd");
  await page.waitForFunction(() =>
    window.hostTools.calls.some(
      ([command, args]) =>
        command === "remote_terminal_write" &&
        args.sessionId === "laptop-machine-shell-1",
    ),
  );

  const forward = async (url) => {
    await root().getByLabel("Remote port", { exact: true }).fill("5173");
    await button("Forward port").click();
    await root().getByText(url, { exact: true }).waitFor();
  };
  await tab("Previews");
  await expectPreviewWidth(button("Forward port"));
  await forward("http://127.0.0.1:25173/");
  await button("Open options for port 5173").click();
  await exact("menuitem", "Open in browser").click();
  await button("Open in Lynx").click();
  await page.waitForFunction(() => {
    const placement = window.hostTools.placements.at(-1);
    const bounds = [...document.querySelectorAll("main")]
      .at(-1)
      .getBoundingClientRect();
    return (
      placement?.width > 0 &&
      Math.abs(placement.x + placement.width - bounds.right) <= 2
    );
  });
  const address = root().getByLabel("Web address", { exact: true });
  const nested = "http://127.0.0.1:25173/orders/42?mode=edit#items";
  const setBrowserState = (url, error) =>
    page.evaluate(
      async ({ url, error }) => {
        const { useBrowserStore } =
          await import("/src/browser/browser-store.ts");
        const browser = useBrowserStore.getState();
        browser.apply({ ...browser.state, url, loading: false, error });
      },
      { url, error },
    );
  await setBrowserState(nested, "net::ERR_CONNECTION_REFUSED");
  await root()
    .getByText("The preview page didn’t load", { exact: true })
    .waitFor();
  assert.equal(await button("Reconnect").count(), 0);
  await setBrowserState(nested, null);
  const beforeReconnect = await page.evaluate(
    () => window.hostTools.browserCalls,
  );
  await page.evaluate(() => {
    window.hostTools.holdReconnect = true;
    window.hostTools.tunnels.find(
      (tunnel) => tunnel.hostId === "laptop",
    ).state = "disconnected";
  });
  await root().getByText("SSH connection lost", { exact: true }).waitFor();
  await button("Back to previews").waitFor();
  assert.equal(await address.inputValue(), nested);
  assert.equal(await button("Reload").isDisabled(), true);
  await capture("03-preview-ssh-disconnected.png");
  await button("Reconnect").click();
  await root()
    .getByText("Reconnecting to the SSH host…", { exact: true })
    .waitFor();
  assert.equal(await button("Reconnect").isDisabled(), true);
  await page.waitForFunction(() =>
    window.hostTools.tunnels.some(
      (tunnel) => tunnel.hostId === "laptop" && tunnel.state === "connecting",
    ),
  );
  await page.evaluate(() => {
    window.hostTools.tunnels.find(
      (tunnel) => tunnel.hostId === "laptop",
    ).state = "ready";
  });
  await button("Reconnect").waitFor({ state: "hidden" });
  await button("Back to previews").waitFor();
  assert.equal(await address.inputValue(), nested);
  assert.deepEqual(
    await page.evaluate(() => window.hostTools.browserCalls),
    beforeReconnect,
  );
  await button("Back to previews").click();

  await selectHost("Build desktop");
  await forward("http://127.0.0.1:15173/");
  assert.equal(await exact("button", "Remote actions").count(), 1);
  const previews = root()
    .getByRole("list")
    .filter({
      has: exact("button", "Open in Lynx"),
    });
  for (const width of [1920, 860, 1370]) {
    await page.setViewportSize({ width, height: 860 });
    await expectPreviewWidth(previews);
    await expectPreviewWidth(button("Forward port"));
  }
  await capture("02-machine-previews.png");
  await button("Actions for port 5173").click();
  await exact("menuitem", "Close tunnel").click();
  await root().getByText("This host has no forwarded ports.").waitFor();

  await tab("Terminal");
  await expectUnclutteredShell();
  await page.evaluate(() => {
    window.hostTools.shellChannels.desktop.onmessage({
      kind: "exit",
      code: 255,
    });
  });
  await button("Connect").click();
  await expectUnclutteredShell();
  await exact("button", "Remote actions").click();
  await exact("menuitem", "Remove machine").click();
  const confirm = exact("dialog", "Remove this machine?");
  await confirm
    .getByRole("button", { name: "Remove machine", exact: true })
    .click();
  await tab("Terminal");
  await expectUnclutteredShell();
  assert.equal(
    await page.evaluate(() =>
      window.hostTools.calls.some(
        ([command, args]) =>
          command === "remote_terminal_close" &&
          args.sessionId === "laptop-machine-shell-1",
      ),
    ),
    false,
  );
  // If a failed write leaves the old transport attached, retry must close
  // that transport before starting a new one, without exposing Disconnect.
  await page.evaluate(() => {
    window.hostTools.failNextWrite = true;
  });
  await terminal().locator("textarea").focus();
  await page.keyboard.type("x");
  await root().getByText("Test SSH write failed", { exact: true }).waitFor();
  await button("Connect").click();
  await expectUnclutteredShell();
  await tab("Previews");
  await root().getByText("http://127.0.0.1:25173/", { exact: true }).waitFor();

  const calls = await page.evaluate(() => window.hostTools.calls);
  assert.deepEqual(
    calls
      .filter(([command]) => command === "remote_host_terminal_open")
      .map(([, args]) => args.hostId),
    ["desktop", "laptop", "desktop", "laptop"],
  );
  assert.deepEqual(
    calls.filter(([command]) => command.startsWith("remote_host_preview_open")),
    [
      [
        "remote_host_preview_open_external",
        { hostId: "laptop", id: "laptop-tunnel" },
      ],
      ["remote_host_preview_open", { hostId: "laptop", id: "laptop-tunnel" }],
    ],
  );
  assert.ok(!calls.some(([command]) => command === "remote_checkout_open"));
  const laptopClose = calls.findIndex(
    ([command, args]) =>
      command === "remote_terminal_close" &&
      args.sessionId === "laptop-machine-shell-1",
  );
  assert.ok(laptopClose >= 0);
  assert.ok(
    laptopClose <
      calls.findLastIndex(
        ([command, args]) =>
          command === "remote_host_terminal_open" && args.hostId === "laptop",
      ),
  );
  const sidebar = exact("complementary", "Remote");
  const dialog = page.getByRole("dialog");
  const actionIn = (name) => dialog.getByRole("button", { name, exact: true });
  const didSave = () =>
    page.evaluate(() =>
      window.hostTools.calls.some(([c]) => c === "remote_host_save"),
    );
  const startAdd = async (alias) => {
    await sidebar
      .getByRole("button", { name: "Add machine", exact: true })
      .click();
    await dialog.getByLabel("Host", { exact: true }).fill(alias);
    await dialog.getByLabel("Host", { exact: true }).press("Enter");
    await dialog.getByText("GitHub CLI (optional)").waitFor();
  };
  const finishAdd = async () => {
    await actionIn("Continue").click();
    await actionIn("Skip project").click();
    await dialog.waitFor({ state: "hidden" });
  };
  const prepare = () => page.getByRole("dialog", { name: "Prepare host" });
  const inPrepare = (name) =>
    prepare().getByRole("button", { name, exact: true });
  const openPrepare = () =>
    dialog
      .getByRole("button", { name: "Install", exact: true })
      .first()
      .click();

  await startAdd("debian-dev");
  assert.equal(await didSave(), false, "no unchecked host is saved");
  assert.equal(await actionIn("Skip project").count(), 0);
  assert.equal(
    await page.evaluate(() =>
      window.hostTools.calls.some(([c]) => c === "remote_host_setup_install"),
    ),
    false,
  );
  await capture("04-host-setup-missing.png");

  await openPrepare();
  await inPrepare("Install required tools").click();
  await prepare()
    .getByText(/Installation did not finish/)
    .waitFor();
  await inPrepare("Install required tools").click();
  await prepare().getByText("Host ready").waitFor();
  await capture("05-host-setup-ready.png");
  await inPrepare("Done").click();
  await finishAdd();

  await startAdd("fedora-sudo");
  await openPrepare();
  await prepare().getByText("DNF", { exact: true }).waitFor();
  await inPrepare("Install with sudo").click();
  const setupTerminal = prepare().getByRole("region", {
    name: "Install with sudo",
  });
  await setupTerminal.locator(".xterm").waitFor();
  await capture("06-host-setup-sudo.png");
  await inPrepare("Close installer").click();
  await prepare()
    .getByText(/Installer connection closed/)
    .waitFor();
  await page.waitForFunction(() =>
    window.hostTools.calls.some(
      ([c, a]) =>
        c === "remote_terminal_close" && a.sessionId === "setup-session",
    ),
  );
  await inPrepare("Install with sudo").click();
  await setupTerminal.locator(".xterm").waitFor();
  await page.evaluate(() => {
    window.hostTools.sudoReady = true;
    window.hostTools.setupChannel.onmessage({ kind: "exit", code: 0 });
  });
  await prepare().getByText("Host ready").waitFor();
  await inPrepare("Done").click();
  await finishAdd();

  assert.deepEqual(errors, []);
  console.log(
    "Remote host surface: centered Connect, host preparation and recovery, per-host tunnels, previews and removal passed.",
  );
} finally {
  await browser?.close();
  server.kill();
}
