/**
 * Boot the real frontend with its existing in-memory Tauri bridge and drive Lynx Next.
 * Usage: node e2e/lynx-next.mjs. Set LYNX_NEXT_SHOTS to capture synthetic data.
 */
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, realpathSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { createServer } from "vite";

const require = createRequire(import.meta.url);
const axeSource = readFileSync(require.resolve("axe-core/axe.min.js"), "utf8");
const root = process.cwd();
const port = Number(process.env.LYNX_NEXT_PORT ?? 14539);
const shots = process.env.LYNX_NEXT_SHOTS;
const executablePath = [
  process.env.CHROME_PATH,
  "/usr/bin/chromium",
  "/usr/bin/google-chrome",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
].find((path) => path && existsSync(path));
assert(executablePath, "Install Chromium or set CHROME_PATH.");

const server = await createServer({
  root,
  server: {
    host: "127.0.0.1",
    port,
    strictPort: true,
    fs: { allow: [root, realpathSync(join(root, "node_modules"))] },
  },
});
await server.listen();
const host = `http://127.0.0.1:${port}`;
let browser;
let checks = 0;

async function test(name, action) {
  await action();
  checks++;
  console.log(`PASS ${name}`);
}

async function shot(page, name) {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.evaluate(() => document.fonts.ready);
  await page.mouse.move(3, 3);
  if (name.startsWith("04-") || name.startsWith("05-")) {
    await page.waitForFunction(
      () => document.querySelectorAll("[data-sonner-toast]").length === 0,
      null,
      { timeout: 6500 },
    );
  }
  await page.screenshot({
    path: join(shots, `${name}.jpg`),
    quality: 88,
    animations: "disabled",
  });
}

const next = (page) =>
  page.getByRole("dialog", { name: "Lynx Next workbench" });
const section = (page, name) =>
  next(page)
    .getByRole("navigation")
    .getByRole("button", { name, exact: true })
    .click();
function action(page, name) {
  return next(page).getByRole("button", { name, exact: true });
}
const open = async (page) => {
  await page
    .getByRole("button", { name: "Settings", exact: true })
    .first()
    .click();
  await page.getByRole("button", { name: "Advanced", exact: true }).click();
  await page
    .getByRole("button", { name: "Open Lynx Next", exact: true })
    .click();
  await next(page).waitFor();
};

async function recordCommands(page) {
  await page.evaluate(() => {
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    window.__nextCommands = [];
    ipc.invoke = (...args) => {
      window.__nextCommands.push(args);
      return invoke.apply(ipc, args);
    };
  });
}
async function sent(page, command) {
  return page.evaluate(
    (name) => window.__nextCommands.filter(([entry]) => entry === name),
    command,
  );
}

try {
  browser = await chromium.launch({
    executablePath,
    headless: true,
    args: ["--no-sandbox", "--disable-gpu"],
  });
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 },
    colorScheme: "dark",
  });
  context.setDefaultTimeout(8000);
  const errors = [];
  async function reloadDesktop(previous) {
    await previous?.close();
    const page = await context.newPage();
    page.on("pageerror", (error) => errors.push(error.message));
    await page.goto(host + "/?mock=full");
    return page;
  }
  let desktop = await reloadDesktop();
  await test("stable frontend does not enter Lynx Next; Settings → Advanced opens it", async () => {
    assert.equal(await next(desktop).count(), 0);
    await open(desktop);
    await next(desktop)
      .getByRole("button", { name: /Researcher/i })
      .waitFor();
    await shot(desktop, "01-inbox-desktop");
  });
  await test("Inbox uses team signals; keyboard selection/focus and search", async () => {
    await next(desktop)
      .getByRole("button", { name: /Researcher/i })
      .click();
    const old = await next(desktop)
      .locator(".wb-row[aria-current]")
      .innerText();
    await desktop.keyboard.press("j");
    const selected = next(desktop).locator(".wb-row[aria-current]");
    assert.notEqual(await selected.innerText(), old);
    assert.equal(
      await selected.evaluate((element) => element === document.activeElement),
      true,
    );
    await desktop.keyboard.press("k");
    assert.equal(await selected.innerText(), old);
    await desktop.keyboard.press("/");
    const search = next(desktop).getByRole("searchbox");
    assert.equal(
      await search.evaluate((element) => element === document.activeElement),
      true,
    );
    await search.fill("no such signal @ 777");
    assert.equal(
      await next(desktop).getByText("No signals in this view.").isVisible(),
      true,
    );
    await search.fill("");
  });
  await test("Dismissal persists across reload, then restores without affecting Team", async () => {
    await action(desktop, "Dismiss").click();
    await action(desktop, "Dismissed").click();
    assert.match(
      await next(desktop).locator(".wb-row[aria-current]").innerText(),
      /Researcher/i,
    );
    desktop = await reloadDesktop(desktop);
    await open(desktop);
    assert.equal(
      await next(desktop)
        .getByRole("button", { name: /Researcher/i })
        .count(),
      0,
    );
    await action(desktop, "Dismissed").click();
    await action(desktop, "Restore").click();
    await action(desktop, "All").click();
    await next(desktop)
      .getByRole("button", { name: /Researcher/i })
      .waitFor();
  });
  await test("Mission form retains work in progress after leaving and reload", async () => {
    await section(desktop, "Missions");
    const fill = (name, content) =>
      next(desktop).getByLabel(name, { exact: true }).fill(content);
    await fill("Mission title", "Make token renewal predictable");
    await fill(
      "Outcome",
      "Customers stay signed in while the session token renews. Keep the existing recovery flow.",
    );
    await fill(
      "Scope and boundaries",
      "Review token refresh behavior and its tests. Do not change production credentials or the sign-in screen.",
    );
    await fill(
      "Acceptance criteria",
      "Expired token renews once\nConcurrent tabs share a successful retry",
    );
    await section(desktop, "Inbox");
    await section(desktop, "Missions");
    assert.equal(
      await next(desktop).getByLabel("Mission title").inputValue(),
      "Make token renewal predictable",
    );
    desktop = await reloadDesktop(desktop);
    await open(desktop);
    await section(desktop, "Missions");
    assert.match(
      await next(desktop).getByLabel("Scope and boundaries").inputValue(),
      /production credentials/,
    );
  });
  await recordCommands(desktop);
  await test("Preview and activation do not dispatch or publish; explicit Team note handoff uses IPC", async () => {
    await action(desktop, "Preview handoff").click();
    assert.equal(await action(desktop, "Publish Team note").count(), 0);
    await shot(desktop, "02-mission-handoff");
    await action(desktop, "Activate mission").click();
    assert.equal(
      await sent(desktop, "team_note_save").then((v) => v.length),
      0,
    );
    assert.equal(await action(desktop, "Complete mission").isDisabled(), true);
    await action(desktop, "Publish Team note").click();
    await next(desktop)
      .getByText("Saved in Team Notes.", { exact: true })
      .waitFor();
    const [[, write]] = await sent(desktop, "team_note_save");
    assert.equal(write.expected, null);
    assert.match(write.content, /Scope and boundaries/);
    assert.match(write.content, /- \[ \] Expired token renews once/);
    for (const check of await next(desktop).getByRole("checkbox").all())
      await check.check();
    await action(desktop, "Complete mission").click();
    await action(desktop, "Update Team note").click();
    await next(desktop)
      .getByText("Team note is up to date", { exact: true })
      .waitFor();
    const [, [, update]] = await sent(desktop, "team_note_save");
    assert.equal(update.expected, write.content);
    assert.equal(update.worktree, write.worktree);
    assert.match(update.content, /- \[x\] Concurrent tabs/);
    await shot(desktop, "03-mission-complete");
    await action(desktop, "Open Team note").click();
    await next(desktop).waitFor({ state: "hidden" });
    await desktop
      .getByText(/Mission [0-9a-f]{8} · Make token renewal predictable/)
      .first()
      .waitFor();
  });

  await test("An outside edit prevents a false in-sync claim and is not overwritten", async () => {
    await open(desktop);
    await section(desktop, "Missions");
    const [, [, saved]] = await sent(desktop, "team_note_save");
    const changed = await desktop.evaluate(
      async (args) =>
        window.__TAURI_INTERNALS__.invoke("team_note_save", {
          ...args,
          expected: args.content,
          content: "Edited outside the workbench",
        }),
      saved,
    );
    assert.equal(changed, true);
    await next(desktop)
      .getByText(/Team note changed outside this mission/)
      .waitFor();
    assert.equal(await action(desktop, "Update Team note").count(), 0);
    assert.equal(
      await next(desktop).getByText("Team note is up to date").count(),
      0,
    );
    await action(desktop, "Back to workspace").click();
  });

  await test("Review fetches remote evidence separately and opens an exact local diff", async () => {
    await open(desktop);
    await section(desktop, "Review");
    const worktrees = next(desktop).getByRole("combobox");
    const all = await worktrees.getByRole("option").allTextContents();
    const branch = all.find((label) => label.includes("feat/auth"));
    assert(branch, "Mock must contain a feat/auth worktree");
    await worktrees.selectOption({ label: branch });
    assert.equal((await sent(desktop, "get_pull_request")).length, 0);
    await action(desktop, "Fetch PR checks").click();
    await next(desktop).getByText("Checks failed", { exact: true }).waitFor();
    assert.equal((await sent(desktop, "get_pull_request")).length, 1);
    await shot(desktop, "04-review-evidence");
    const diff = next(desktop)
      .getByRole("button", { name: /Open Staged diff/ })
      .first();
    await diff.click();
    await next(desktop).waitFor({ state: "hidden" });
    await desktop.waitForFunction(() =>
      window.__nextCommands.some(
        ([name, args]) =>
          name === "read_file_diff" && args.source?.kind === "staged",
      ),
    );
  });
  await test("Bot Studio requires explicit create and leaves turn execution idle", async () => {
    await open(desktop);
    await section(desktop, "Bot Studio");
    await next(desktop).getByLabel("Bot name").fill("Release reviewer");
    await next(desktop).getByLabel("Provider").selectOption("chatgpt");
    await next(desktop)
      .getByLabel("Instructions")
      .fill(
        "Review local diffs and report missing tests. Ask before publishing.",
      );
    await action(desktop, "Review bot setup").click();
    assert.equal((await sent(desktop, "bots_create")).length, 0);
    await shot(desktop, "05-bot-studio");
    await action(desktop, "Create bot").click();
    await next(desktop)
      .getByText(/Release reviewer is ready in Bots/)
      .waitFor();
    const [[, args]] = await sent(desktop, "bots_create");
    assert.equal(args.bot.provider, "chatgpt");
    assert.equal(args.bot.team, null);
    assert.equal(args.bot.model, null);
    assert.equal((await sent(desktop, "bots_chat")).length, 0);
    await action(desktop, "Open Release reviewer").click();
    await next(desktop).waitFor({ state: "hidden" });
    await desktop
      .getByText("Release reviewer", { exact: true })
      .first()
      .waitFor();
  });

  const narrow = await browser.newPage({
    viewport: { width: 900, height: 560 },
    colorScheme: "dark",
  });
  await narrow.goto(host + "/?mock=full&next=1");
  await next(narrow)
    .getByRole("button", { name: /Researcher/i })
    .waitFor();
  await test("900×560 keeps first primary action visible with no horizontal overflow", async () => {
    const box = await action(narrow, "Open in Team").boundingBox();
    assert(box && box.y + box.height <= 560);
    assert(
      await next(narrow).evaluate(
        (element) => element.scrollWidth <= element.clientWidth,
      ),
    );
    await shot(narrow, "06-inbox-compact");
  });
  await test("Axe has no serious or critical issues in compact Inbox", async () => {
    await narrow.addScriptTag({ content: axeSource });
    const violations = await narrow.evaluate(async () => {
      const result = await window.axe.run(".lynx-workbench", {
        runOnly: ["wcag2a", "wcag2aa", "wcag21aa"],
      });
      return result.violations
        .filter(({ impact }) => impact === "critical" || impact === "serious")
        .map(({ id, nodes }) => [id, nodes.map(({ target }) => target)]);
    });
    assert.deepEqual(violations, []);
  });
  await test("Escape returns to the workspace; frontend has no unhandled errors", async () => {
    await narrow.keyboard.press("Escape");
    await next(narrow).waitFor({ state: "hidden" });
    assert.deepEqual(errors, []);
  });
  console.log(`PASS ${checks} browser scenarios (mock IPC, not native Tauri)`);
} finally {
  await browser?.close();
  await server.close();
}
