// Invoked by the real-SSH Rust integration test. Each host has its own Vite root.
import assert from "node:assert/strict";
import { readFile, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { chromium } from "playwright-core";
import { createServer } from "vite";

const [fixturePath, alphaUrl, betaUrl] = process.argv.slice(2);
const { hosts } = JSON.parse(await readFile(fixturePath, "utf8"));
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
    const forward = join(dirname(fixturePath), `${name}.forward`);
    await writeFile(forward, String(vite.httpServer.address().port), {
      flag: "wx",
    });
    temporaryFiles.push(forward);
  }

  browser = await chromium.launch({
    executablePath: process.env.CHROME_PATH,
    headless: true,
    args: ["--no-sandbox"],
  });
  const pages = await Promise.all(
    [
      ["alpha", alphaUrl],
      ["beta", betaUrl],
    ].map(async ([name, url]) => {
      const page = await browser.newPage();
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
      await page.goto(url, { timeout: 12000, waitUntil: "domcontentloaded" });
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
} finally {
  await browser?.close();
  await Promise.allSettled(running.map((vite) => vite.close()));
  await Promise.allSettled(
    temporaryFiles.map((file) => rm(file, { force: true })),
  );
}
