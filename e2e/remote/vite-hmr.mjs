// Invoked by the real-SSH Rust integration test. Each host has its own Vite root.
import assert from "node:assert/strict";
import { readFile, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { chromium } from "playwright-core";
import { createServer } from "vite";

const [fixturePath] = process.argv.slice(2);
const { hosts, allowDevServers } = JSON.parse(
  await readFile(fixturePath, "utf8"),
);
assert.ok(allowDevServers, "Start the SSH fixture with --allow-dev-servers");
const ports = [];
const running = [];
const temporaryFiles = [];
let browser;
try {
  for (const name of ["alpha", "beta"]) {
    const { root } = hosts[name];
    assert.equal(root, join(dirname(fixturePath), name, "checkout"));
    const file = join(root, "main.js");
    const page = join(root, "index.html");
    await writeFile(
      page,
      '<!doctype html><h1 id="app"></h1><script type="module" src="/main.js"></script>',
      { flag: "wx" },
    );
    temporaryFiles.push(page);
    await writeFile(
      file,
      `document.querySelector("#app").textContent = "${name}-before"; import.meta.hot.accept();\n`,
      { flag: "wx" },
    );
    temporaryFiles.push(file);
    const vite = await createServer({
      root,
      configFile: false,
      cacheDir: join(dirname(fixturePath), name, "vite-cache"),
      optimizeDeps: { noDiscovery: true, include: [] },
      clearScreen: false,
      logLevel: "silent",
      server: { host: "127.0.0.1", port: 0 },
    });
    running.push(vite);
    await vite.listen();
    ports.push(vite.httpServer.address().port);
  }

  // Keep both listening sockets bound while Rust opens previews for their ports.
  const input = createInterface({ input: process.stdin });
  const lines = input[Symbol.asyncIterator]();
  process.stdout.write(JSON.stringify(ports) + "\n");
  let alphaUrl, betaUrl;
  try {
    const { value } = await lines.next();
    assert.ok(value, "Expected the two preview URLs from the Rust test");
    [alphaUrl, betaUrl] = JSON.parse(value);
  } finally {
    input.close();
  }

  browser = await chromium.launch({
    executablePath: process.env.CHROME_PATH,
    headless: true,
    args: ["--no-sandbox"],
  });
  const directSockets = [];
  const pages = await Promise.all(
    [
      ["alpha", alphaUrl],
      ["beta", betaUrl],
    ].map(async ([name, url]) => {
      const page = await browser.newPage();
      page.on("websocket", (socket) => {
        if (new URL(socket.url()).host !== new URL(url).host) {
          directSockets.push(name);
        }
      });
      await page.addInitScript(() => {
        sessionStorage.loads = Number(sessionStorage.loads || 0) + 1;
      });
      const socket = page.waitForEvent("websocket", {
        predicate: (socket) => new URL(socket.url()).host === new URL(url).host,
        timeout: 12000,
      });
      const connected = page.waitForEvent("console", {
        predicate: (message) => message.text() === "[vite] connected.",
        timeout: 12000,
      });
      const address =
        name === "alpha"
          ? new URL("/orders/42?mode=edit#items", url).href
          : url;
      await page.goto(address, {
        timeout: 12000,
        waitUntil: "domcontentloaded",
      });
      await page.getByText(`${name}-before`, { exact: true }).waitFor();
      await Promise.all([socket, connected]);
      return page;
    }),
  );

  // The parent now edits the real remote file via SSH (not a test-only local write).
  process.stdout.write("READY_FOR_SSH_EDIT\n");
  await pages[0]
    .getByText("alpha-after", { exact: true })
    .waitFor({ timeout: 12000 });
  assert.equal(await pages[1].locator("#app").textContent(), "beta-before");
  for (const page of pages) {
    assert.equal(await page.evaluate(() => sessionStorage.loads), "1");
  }
  process.stdout.write(
    "PASS: alpha updated over HMR; beta unchanged; neither page reloaded\n",
  );

  const [alpha, beta] = pages;
  const originalAddress = alpha.url();
  await alpha.evaluate(() => localStorage.setItem("lynx-test-draft", "unsent"));
  // Vite reconnects its own socket after losing the SSH connection. Do not
  // replace the tab, navigate it from the harness, or transfer its storage.
  const reconnected = alpha.waitForEvent("console", {
    predicate: (message) => message.text() === "[vite] connected.",
    timeout: 20000,
  });
  process.stdout.write("READY_FOR_SSH_DROP\n");
  await reconnected;
  assert.equal(alpha.url(), originalAddress);
  assert.equal(
    await alpha.evaluate(() => localStorage.getItem("lynx-test-draft")),
    "unsent",
  );
  process.stdout.write("READY_FOR_SECOND_SSH_EDIT\n");
  await alpha.getByText("alpha-recovered", { exact: true }).waitFor();
  assert.equal(await beta.locator("#app").textContent(), "beta-before");
  assert.equal(await beta.evaluate(() => sessionStorage.loads), "1");
  assert.deepEqual(
    directSockets,
    [],
    "Vite WebSockets must use their previews",
  );
  process.stdout.write(
    "RECOVERED: same origin, nested URL and storage; HMR resumed; beta unaffected\n",
  );
} finally {
  await browser?.close();
  await Promise.allSettled(running.map((vite) => vite.close()));
  await Promise.allSettled(
    temporaryFiles.map((file) => rm(file, { force: true })),
  );
}
