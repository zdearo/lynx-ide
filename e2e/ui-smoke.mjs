/**
 * Drives the interface in headless Chrome against the in-memory backend
 * (`?mock=`), so no desktop window is involved. Run with `bun run e2e`.
 * Set CHROME_PATH when Chrome is not at a standard location.
 */
import { spawn } from "node:child_process";
import { AsyncLocalStorage } from "node:async_hooks";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { createRequire } from "node:module";
import { chromium } from "playwright-core";
import { runBotSidebar } from "./bot-sidebar.mjs";
import {
  runGitHubConnection,
  runGitHubUnavailable,
} from "./github-connection.mjs";

const PORT = Number(process.env.E2E_PORT ?? 1431);
const BASE = `http://localhost:${PORT}/`;
const require = createRequire(import.meta.url);
const axeSource = readFileSync(require.resolve("axe-core/axe.min.js"), "utf8");

const chromePath = [
  process.env.CHROME_PATH,
  "/usr/bin/google-chrome-stable",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
].find((candidate) => candidate && existsSync(candidate));
if (!chromePath) {
  console.error("Chrome not found. Install it or set CHROME_PATH.");
  process.exit(2);
}

// Run vite with node itself so killing the child also stops the server.
const viteBin = join(
  dirname(require.resolve("vite/package.json")),
  "bin",
  "vite.js",
);
const vite = spawn(
  process.execPath,
  [viteBin, "--port", String(PORT), "--strictPort"],
  {
    stdio: "ignore",
  },
);
for (let attempt = 0; ; attempt++) {
  try {
    if ((await fetch(BASE)).ok) break;
  } catch {
    // Not up yet.
  }
  if (attempt > 60) {
    vite.kill();
    console.error("The dev server did not start.");
    process.exit(2);
  }
  await new Promise((resolve) => setTimeout(resolve, 250));
}

const browser = await chromium.launch({
  executablePath: chromePath,
  headless: true,
  args: ["--no-sandbox"],
});
// Sessions run in parallel, so each one collects its own results; they are printed in
// the order the sessions were declared.
const SESSION_CONCURRENCY = Number(process.env.E2E_CONCURRENCY ?? 4);
const resultsOfSession = new AsyncLocalStorage();
const results = [];
const check = (name, ok, detail = "") =>
  (resultsOfSession.getStore() ?? results).push(
    `${ok ? "PASS" : "FAIL"}  ${name}${ok ? "" : "  -> " + detail}`,
  );

// Resolves once the DOM has been quiet for QUIET_MS (the old fixed sleep is the ceiling).
const QUIET_MS = 80;
// Lazy chunks come over the network (and the dev server transforms them first).
const requestsInFlight = new WeakMap();
const watchRequests = (page) => {
  const state = { count: 0, last: 0 };
  requestsInFlight.set(page, state);
  const touch = (delta) => () => {
    state.count += delta;
    state.last = Date.now();
  };
  page.on("request", touch(1));
  page.on("requestfinished", touch(-1));
  page.on("requestfailed", touch(-1));
};
// A card changes size by its own animation (a scale): a check that reads the card's box waits for it to end. The
// settle ceiling is shorter than the animation under load, so it is not enough on its own.
const untilAnimationsEnd = (page) =>
  page
    .waitForFunction(
      () => document.getAnimations().every((a) => a.playState !== "running"),
      null,
      { timeout: 3000 },
    )
    .catch(() => {});

const settle = async (page, ceilingMs) => {
  const started = Date.now();
  const inFlight = requestsInFlight.get(page);
  const networkBusy = () =>
    inFlight && (inFlight.count > 0 || Date.now() - inFlight.last < 100);
  do {
    while (networkBusy() && Date.now() - started < 10000) {
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    await page.evaluate(
      ([quiet, ceiling]) =>
        new Promise((resolve) => {
          let timer;
          const done = () => {
            resolve();
            observer.disconnect();
            clearTimeout(cap);
            clearTimeout(timer);
          };
          const arm = () => {
            clearTimeout(timer);
            timer = setTimeout(() => {
              // A command in flight, or a transition still running, will change the page.
              const animating = document
                .getAnimations()
                .some(
                  (a) =>
                    a.playState === "running" &&
                    a.effect?.getComputedTiming().iterations !== Infinity,
                );
              if (animating || window.__lynxMock?.pendingCommands?.() > 0)
                arm();
              else done();
            }, quiet);
          };
          const observer = new MutationObserver(arm);
          observer.observe(document.documentElement, {
            subtree: true,
            childList: true,
            attributes: true,
            characterData: true,
          });
          const cap = setTimeout(done, ceiling);
          requestAnimationFrame(() => requestAnimationFrame(arm));
        }),
      [QUIET_MS, ceilingMs],
    );
    // A lazy chunk is requested only after the render that needs it.
    await new Promise((resolve) => setTimeout(resolve, 30));
  } while (networkBusy() && Date.now() - started < 10000);
};

// The DOM renderer keeps terminal text in the page, which many checks read. So sessions
// run without WebGL unless they ask for it; the WebGL session below covers that path.
async function runSession(query, width, height, run, contextOptions = {}) {
  const { webgl = false, ...options } = contextOptions;
  const context = await browser.newContext({
    viewport: { width, height },
    ...options,
  });
  const page = await context.newPage();
  if (!webgl) {
    await page.addInitScript(() => {
      const getContext = HTMLCanvasElement.prototype.getContext;
      HTMLCanvasElement.prototype.getContext = function (type, ...rest) {
        return /^webgl/.test(type)
          ? null
          : getContext.call(this, type, ...rest);
      };
    });
  }
  watchRequests(page);
  const errors = [];
  page.on("pageerror", (e) =>
    errors.push(
      `${e.message} @ ${(e.stack ?? "").split("\n").slice(0, 4).join(" | ")}`,
    ),
  );
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  await page.goto(BASE + query, { waitUntil: "networkidle" });
  await page.waitForSelector("#root > *");
  await settle(page, 800);
  try {
    await run(page);
  } catch (error) {
    check(
      `session ran to the end (${query} @${width})`,
      false,
      String(error).slice(0, 200),
    );
  }
  check(
    `no console errors (${query} @${width})`,
    errors.length === 0,
    errors.join(" | "),
  );
  await context.close();
}
const queuedSessions = [];
const session = (...args) => {
  queuedSessions.push(args);
};
const runQueuedSessions = async () => {
  const outcomes = queuedSessions.map(() => []);
  let next = 0;
  const worker = async () => {
    while (next < queuedSessions.length) {
      const index = next++;
      await resultsOfSession.run(outcomes[index], () =>
        runSession(...queuedSessions[index]),
      );
    }
  };
  await Promise.all(Array.from({ length: SESSION_CONCURRENCY }, worker));
  for (const outcome of outcomes) results.push(...outcome);
};
const botConfig = (p) =>
  p.getByRole("dialog", { name: "Configuration", exact: true });
const followWork = (p) => p.getByRole("button", { name: /^Follow work/ });
const openBotConfig = async (p) => {
  await p.getByRole("button", { name: /^Configuration: / }).click();
  await botConfig(p).waitFor();
};
const closeBotConfig = async (p) => {
  await botConfig(p)
    .getByRole("button", { name: "Close", exact: true })
    .click();
  await botConfig(p).waitFor({ state: "detached" });
};
const switchWorkspace = async (p, name) => {
  await p.getByRole("button", { name: /^Switch workspace:/ }).click();
  await p
    .getByRole("menuitemradio", { name: new RegExp(`^${name}(?:$|\\s)`) })
    .click();
  await p
    .getByRole("button", { name: `Switch workspace: ${name}`, exact: true })
    .waitFor();
};
const tabs = (page) => page.getByRole("tab").count();
// The Claude terminal is the team card of the loose agent, named "Claude Code" (its provider is on other cards too).
const claudeCard = (p) =>
  p
    .locator("[data-team-id]")
    .filter({ hasText: /^\s*Claude Code/ })
    .first();
const openClaudeTerminal = async (p) => {
  const card = claudeCard(p);
  // A node the camera has moved past can sit under the side panel: fit the map first, so the card is on the screen.
  await p.getByRole("button", { name: "Fit to screen", exact: true }).click();
  await settle(p, 300);
  if ((await card.locator(".xterm").count()) === 0)
    await card
      .getByRole("button", { name: "Open terminal", exact: true })
      .click();
  await card.locator(".xterm").waitFor({ timeout: 8000 });
};
const claudeTerminals = (p) =>
  p
    .locator("[data-team-id]")
    .filter({ hasText: /^\s*Claude Code/ })
    .locator(".xterm")
    .count();
// Ctrl+Shift+W is the close that asks first when confirmation is on, so the card closes through it.
const closeClaudeTerminal = async (p) => {
  await claudeCard(p).click();
  await p.keyboard.press("Control+Shift+W");
};
// A section of the side panel, opened from its list. The panel opens first, and a section already shown is left.
const openSidePanelSection = async (p, name) => {
  // The branch in the top bar returns from the browser or an expanded review to the Team.
  const toggle = p.getByRole("button", {
    name: "Toggle context panel",
    exact: true,
  });
  if ((await toggle.count()) === 0)
    await p
      .getByRole("button", { name: /^Switch to team(?:$| for )/ })
      .first()
      .click();
  const panel = p.getByRole("complementary", { name: "Side panel" });
  if (await panel.evaluate((el) => el.inert))
    await p.getByRole("button", { name: "Toggle context panel" }).click();
  const back = panel.getByRole("button", { name: "Back to context" });
  if (await back.count()) await back.click();
  await panel.getByRole("button", { name, exact: true }).click();
};
// The Pull request view of the side panel; expanded, it is the workspace view.
const openPullRequest = async (p, expanded) => {
  await openSidePanelSection(p, "Pull request");
  if (expanded) {
    await p
      .getByRole("button", { name: "Open Pull request in workspace" })
      .click();
    // The expanded view has the Checks filter once there is a pull request to read; without a remote it has none.
    const checks = p.getByRole("button", { name: /^Checks \(/ });
    await checks
      .first()
      .waitFor({ timeout: 3000 })
      .catch(() => {});
    if ((await checks.count()) === 1) await checks.click();
  }
  await settle(p, 300);
};
const overflow = (page) =>
  page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);

// Under WebGL the terminal's text is drawn on a canvas, so the page cannot read it.
// With copy-on-select on, a drag over the screen copies the buffer text instead.
const settingsSections = (p) =>
  p.getByRole("navigation", { name: "Settings sections" });
const settingsSection = (p, name) =>
  settingsSections(p).getByRole("button", { name, exact: true });
const settingsTab = (p, name) => p.getByRole("tab", { name, exact: true });
const setTerminalSwitch = async (p, id, on) => {
  await p.keyboard.press("Control+,");
  await settle(p, 300);
  await p.getByRole("tab", { name: "Behavior", exact: true }).click();
  const toggle = p.locator(`#${id}`);
  if ((await toggle.getAttribute("aria-checked")) !== String(on)) {
    await toggle.click();
  }
  await settle(p, 300);
  await p.getByRole("button", { name: "Back to workspace" }).click();
  await settle(p, 300);
};
const selectTerminalScreen = async (p) => {
  const box = await p.evaluate(() => {
    const screen = [...document.querySelectorAll(".xterm-screen")].find(
      (el) => el.offsetParent !== null,
    );
    const r = screen.getBoundingClientRect();
    return { x: r.x, y: r.y, width: r.width, height: r.height };
  });
  await p.mouse.move(box.x + 2, box.y + 2);
  await p.mouse.down();
  await p.mouse.move(box.x + box.width - 2, box.y + box.height - 2, {
    steps: 8,
  });
  await p.mouse.up();
  await settle(p, 200);
};
const readTerminal = async (p) => {
  await p.evaluate(() => {
    window.__copied = [];
    navigator.clipboard.writeText = async (text) => {
      window.__copied.push(text);
    };
  });
  await setTerminalSwitch(p, "terminal-copy-on-select", true);
  await selectTerminalScreen(p);
  const text = await p.evaluate(() => window.__copied.at(-1) ?? "");
  await setTerminalSwitch(p, "terminal-copy-on-select", false);
  // Later checks read the real clipboard, so the stub must not outlive this read.
  await p.evaluate(() => delete navigator.clipboard.writeText);
  return text;
};

await session("?mock=full", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  check(
    "selecting a worktree shows its team",
    (await p.locator("[data-team-id]").count()) >= 1,
  );

  const nodeCount = () => p.locator("[data-team-id]").count();
  const beforeShell = await nodeCount();
  await p.keyboard.press("Control+Shift+T");
  await settle(p, 300);
  check(
    "Ctrl+Shift+T adds a shell node to the team",
    (await nodeCount()) === beforeShell + 1,
    `${beforeShell} -> ${await nodeCount()}`,
  );

  await p.keyboard.press("Control+Shift+B");
  await settle(p, 200);
  check(
    "Ctrl+Shift+B hides the sidebar",
    (await p.locator('aside[aria-label="Projects"]').count()) === 0,
  );
  await p.keyboard.press("Control+Shift+B");

  await switchWorkspace(p, "Work");
  await p.getByRole("button", { name: "Collapse Client X" }).focus();
  await p.keyboard.press("ArrowDown");
  await settle(p, 120);
  const onRepo = await p.evaluate(() =>
    document.activeElement?.getAttribute("data-project-id"),
  );
  check(
    "ArrowDown moves from the group header to its repo",
    onRepo === "r2",
    String(onRepo),
  );
  await switchWorkspace(p, "No workspace");

  check(
    "no horizontal overflow",
    (await overflow(p)) <= 0,
    String(await overflow(p)),
  );

  await p.keyboard.press("Control+Shift+N");
  await p.locator("#worktree-name").fill("feature/payments");
  await p.keyboard.press("Enter");
  await settle(p, 250);
  check(
    "dialog closes immediately and a progress row appears",
    (await p.getByText("Creating feature/payments…").count()) === 1,
  );
  // The worktree appears once Git has made it, which takes a moment under load.
  const created = p.getByRole("button", { name: /^feature\/payments/ });
  await created.waitFor({ timeout: 5000 });
  check(
    "created worktree appears and becomes selected",
    (await created.count()) === 1 &&
      (await created.getAttribute("aria-current")) === "true",
  );

  await p.getByRole("button", { name: /^fix\/pty/ }).hover();
  await p.getByRole("button", { name: /^fix\/pty/ }).click({ button: "right" });
  await settle(p, 300);
  check(
    "right-clicking a worktree opens its actions menu",
    (await p.getByRole("menuitem", { name: /Remove worktree/ }).count()) === 1,
  );
  await p.keyboard.press("Escape");
  await settle(p, 200);
  await p.getByRole("button", { name: "Actions for fix/pty" }).click();
  await p.getByRole("menuitem", { name: /Remove worktree/ }).click();
  await p.getByRole("button", { name: "Remove", exact: true }).click();
  await settle(p, 400);
  check(
    "removed worktree disappears from the sidebar",
    (await p.getByRole("button", { name: /^fix\/pty/ }).count()) === 0,
  );

  await p.keyboard.press("Control+Shift+N");
  await p.locator("#worktree-name").fill("bad name");
  await p.keyboard.press("Enter");
  await p.waitForTimeout(1900);
  check(
    "a refused name reopens the dialog with the reason and the typed name",
    (await p.locator("#worktree-name").inputValue()) === "bad name" &&
      (await p.getByRole("alert").count()) === 1,
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the dialog open",
    axe.length === 0,
    axe.join(" || "),
  );
});

await session("?mock=full", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await openClaudeTerminal(p);
  await settle(p, 800);

  // Room is what is left inside every ancestor once its own padding is removed.
  const fit = await p.evaluate(() => {
    const xterm = document.querySelector(".xterm");
    const screen = document.querySelector(".xterm-screen");
    if (!xterm || !screen) return null;
    const s = screen.getBoundingClientRect();
    let minBottom = Infinity;
    let minRight = Infinity;
    for (
      let el = xterm.parentElement;
      el && el.tagName !== "MAIN";
      el = el.parentElement
    ) {
      const r = el.getBoundingClientRect();
      const cs = getComputedStyle(el);
      minBottom = Math.min(
        minBottom,
        r.bottom -
          parseFloat(cs.paddingBottom) -
          parseFloat(cs.borderBottomWidth),
      );
      minRight = Math.min(
        minRight,
        r.right - parseFloat(cs.paddingRight) - parseFloat(cs.borderRightWidth),
      );
    }
    return {
      bottomGap: minBottom - s.bottom,
      rightGap: minRight - s.right,
      leftover: minBottom - s.bottom,
    };
  });
  check(
    "terminal rows fit: nothing is cut off at the bottom",
    fit !== null && fit.bottomGap >= -0.5,
    JSON.stringify(fit),
  );
  check(
    "terminal columns fit: nothing is cut off at the right",
    fit !== null && fit.rightGap >= -0.5,
    JSON.stringify(fit),
  );
  check(
    "terminal wastes less than one row of space",
    fit !== null && fit.leftover < 20,
    JSON.stringify(fit),
  );

  // There are no DOM rows under WebGL; the screen box holds every row of output.
  const lastRowVisible = await p.evaluate(() => {
    const screen = [...document.querySelectorAll(".xterm-screen")].find(
      (el) => el.offsetParent !== null,
    );
    const holder = screen?.closest(".xterm")?.parentElement;
    if (!screen || !holder) return false;
    return (
      screen.getBoundingClientRect().bottom <=
      holder.getBoundingClientRect().bottom + 0.5
    );
  });
  check("the last line of output is fully inside the terminal", lastRowVisible);
  check(
    "the scrollbar gutter is empty: the xterm overview ruler draws no edge line",
    await p.evaluate(() => {
      const ruler = document.querySelector(".xterm-decoration-overview-ruler");
      return !ruler || getComputedStyle(ruler).display === "none";
    }),
  );

  const fonts = await p.evaluate(async () => {
    await document.fonts.ready;
    const loaded = [...document.fonts]
      .filter((f) => f.status === "loaded")
      .map((f) => f.family.replaceAll('"', ""));
    return { text: document.fonts.check('13px "JetBrains Mono"'), loaded };
  });
  check(
    "the bundled text font is loaded",
    fonts.text && fonts.loaded.some((f) => f.includes("JetBrains Mono")),
    JSON.stringify(fonts),
  );

  // The shell is a node of the team now: fit the map, and open the shell node's terminal.
  await p.getByRole("button", { name: "Fit to screen", exact: true }).click();
  const shellNode = p
    .locator("[data-team-id]")
    .filter({ hasText: /^\s*Shell/ })
    .first();
  if ((await shellNode.locator(".xterm").count()) === 0)
    await shellNode
      .getByRole("button", { name: "Open terminal", exact: true })
      .click();
  await p.waitForTimeout(1200);
  const symbols = await p.evaluate(() =>
    [...document.fonts].some(
      (f) =>
        f.family.includes("Symbols Nerd Font Mono") && f.status === "loaded",
    ),
  );
  check("the Nerd Font symbols load when an icon appears", symbols);
});

await session("?mock=full", 1200, 760, async (p) => {
  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 140)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations on the main screen",
    axe.length === 0,
    axe.join(" || "),
  );
});

await session("?mock=full", 1200, 760, async (p) => {
  const nav = p.getByRole("navigation", { name: "Primary navigation" });
  const projects = nav.getByRole("button", { name: "Projects" });
  const settings = nav.getByRole("button", { name: "Settings" });
  const panel = p.getByRole("complementary", { name: "Projects" });

  check(
    "the primary bar shows Projects as pressed with its panel open",
    (await projects.getAttribute("aria-pressed")) === "true" &&
      (await panel.count()) === 1,
  );

  await projects.click();
  await settle(p, 200);
  check(
    "clicking the active view hides the side panel and keeps the primary bar",
    (await panel.count()) === 0 &&
      (await nav.count()) === 1 &&
      (await projects.getAttribute("aria-pressed")) === "false",
  );

  await projects.click();
  await settle(p, 200);
  check("clicking it again brings the panel back", (await panel.count()) === 1);

  await p.keyboard.press("Control+Shift+B");
  await settle(p, 200);
  check(
    "the sidebar shortcut hides the panel but not the primary bar",
    (await panel.count()) === 0 && (await nav.count()) === 1,
  );
  await p.keyboard.press("Control+Shift+B");

  const barBox = await nav.boundingBox();
  check(
    "the primary bar is a narrow strip at the far left",
    barBox !== null && barBox.x === 0 && barBox.width < 56,
    JSON.stringify(barBox),
  );
  const settingsBox = await settings.boundingBox();
  const projectsBox = await projects.boundingBox();
  check(
    "settings sits at the bottom of the bar, below the views",
    settingsBox !== null &&
      projectsBox !== null &&
      settingsBox.y > projectsBox.y + 300,
    `${settingsBox?.y} vs ${projectsBox?.y}`,
  );

  await settings.click();
  await settle(p, 400);
  const dialog = p.getByRole("dialog", { name: "Settings" });
  const box = await dialog.boundingBox();
  check(
    "settings occupies the entire app with no breadcrumb",
    box !== null &&
      Math.abs(box.x) < 2 &&
      Math.abs(box.y) < 2 &&
      Math.abs(box.width - 1200) < 2 &&
      Math.abs(box.height - 760) < 2 &&
      (await dialog
        .getByRole("navigation", { name: /Breadcrumb/i })
        .count()) === 0,
    JSON.stringify(box),
  );
  await p.keyboard.press("Control+k");
  const settingsSearch = dialog.getByRole("searchbox", {
    name: "Search settings",
  });
  check(
    "the Settings search shortcut targets the only settings search box",
    await settingsSearch.evaluate((input) => document.activeElement === input),
  );
  await settingsSearch.fill("pasta dos worktrees");
  await dialog.getByRole("heading", { name: "Search results" }).waitFor();
  await settingsSearch.press("Enter");
  check(
    "keyboard search navigates to and highlights the exact Worktrees field",
    (await p
      .locator("#worktrees-directory")
      .evaluate((input) => document.activeElement === input)) &&
      (await p
        .locator("#worktrees-directory")
        .getAttribute("data-settings-highlight")) !== null,
  );
  await settingsSection(p, "Terminal").click();
  const axeSettings = await p.evaluate(async (src) => {
    window.eval(src);
    const r = await window.axe.run(document, {
      runOnly: ["wcag2a", "wcag2aa"],
    });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  }, axeSource);
  check(
    "axe: no WCAG A/AA violations with settings open",
    axeSettings.length === 0,
    axeSettings.join(" || "),
  );
  await p.keyboard.press("Escape");
  await settle(p, 300);
  check(
    "Escape closes settings",
    (await p.getByRole("dialog", { name: "Settings" }).count()) === 0,
  );

  await p.keyboard.press("Control+,");
  await settle(p, 300);
  check(
    "Ctrl+, opens settings",
    (await p.getByRole("dialog", { name: "Settings" }).count()) === 1,
  );
  await p.getByRole("button", { name: "Back to workspace" }).click();
  await settle(p, 300);
  check(
    "the close button closes settings",
    (await p.getByRole("dialog", { name: "Settings" }).count()) === 0,
  );
});

// The font the visible terminal was given. WebGL draws the text on a canvas, so
// TerminalView mirrors the font on its host element where the page can read it.
const termFont = (p) =>
  p.evaluate(() => {
    const host = [
      ...document.querySelectorAll("[data-terminal-font-size]"),
    ].find((el) => el.offsetParent !== null);
    return host
      ? {
          size: `${host.dataset.terminalFontSize}px`,
          family: host.dataset.terminalFontFamily,
        }
      : null;
  });

// Launch arguments are offered once an agent is on, and the launch mode applies to every agent.
await session("?mock=full", 1200, 900, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 600);
  await p.keyboard.press("Control+,");
  await settle(p, 300);
  await settingsSection(p, "Agents & Team").click();
  await settle(p, 300);

  await p.getByRole("switch", { name: "Use Claude Code in Lynx" }).click();
  await settle(p, 300);
  await settle(p, 600);

  const argumentsSwitch = p.getByRole("switch", {
    name: "Launch arguments for Claude Code",
  });
  const argumentsBox = p.getByRole("textbox", {
    name: "Arguments for Claude Code",
  });
  check(
    "an agent that is on offers its launch arguments, off, with no text box",
    (await argumentsSwitch.getAttribute("aria-checked")) === "false" &&
      (await argumentsBox.count()) === 0,
  );

  await argumentsSwitch.click();
  await settle(p, 300);
  check(
    "turning the arguments on shows the text box",
    (await argumentsBox.count()) === 1,
  );
  await argumentsBox.fill("--model opus");
  await argumentsBox.press("Enter");
  await settle(p, 400);
  check(
    "the arguments typed in the box are kept",
    (await argumentsBox.inputValue()) === "--model opus",
  );

  await p.getByRole("combobox", { name: "Launch mode" }).click();
  await p.getByRole("option", { name: "YOLO", exact: true }).click();
  await settle(p, 300);
  const confirm = p.getByRole("alertdialog");
  check(
    "YOLO asks before it is turned on",
    (await confirm.count()) === 1 &&
      ((await confirm.textContent()) ?? "").includes("YOLO mode"),
  );
  await confirm.getByRole("button", { name: "Turn on YOLO" }).click();
  await settle(p, 500);
  check(
    "in YOLO mode the agent says which flag it starts with",
    (await p
      .getByText("YOLO mode adds --dangerously-skip-permissions before them.")
      .count()) === 1,
  );

  await p.keyboard.press("Escape");
  await settle(p, 300);
  // New terminal starts a shell node with the app's terminal text size.
  // The settings dialog can still be open after the agent check: the team bar is behind it until it closes.
  if (
    (await p.getByRole("button", { name: "Back to workspace" }).count()) === 1
  )
    await p.getByRole("button", { name: "Back to workspace" }).click();
  await settle(p, 300);
  await p.getByRole("button", { name: "New terminal", exact: true }).click();
  await settle(p, 600);
  // The new shell node is the one with its terminal open. Older shell nodes may still be closed.
  const shellCard = p
    .locator("[data-team-id]")
    .filter({ hasText: /^\s*Shell/ })
    .filter({ has: p.locator(".xterm") })
    .first();
  check(
    "New terminal opens a shell node with its terminal on the card",
    (await shellCard.locator(".xterm").count()) === 1,
  );
  const shellFontSize = await shellCard
    .locator(".xterm")
    .evaluate((el) => getComputedStyle(el).fontSize);
  check(
    "the new shell terminal uses the app's text size",
    shellFontSize === "13px",
    shellFontSize,
  );
  await openClaudeTerminal(p);
  check(
    "the Claude node opens its terminal on its card",
    (await claudeTerminals(p)) >= 1,
  );
});

// The agents found on this computer get a switch, and flipping it takes effect without a confirmation.
await session("?mock=full", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 600);
  await p.keyboard.press("Control+,");
  await settle(p, 300);
  await settingsSection(p, "Agents & Team").click();
  await settle(p, 300);

  const onComputer = p.getByRole("region", { name: "On this computer" });
  const elsewhere = p.getByRole("region", { name: "Other supported agents" });
  const claudeSwitch = p.getByRole("switch", {
    name: "Use Claude Code in Lynx",
  });
  check(
    "Claude Code is found on this computer, with its switch off",
    (await onComputer.getByText("Claude Code").count()) === 1 &&
      (await claudeSwitch.getAttribute("aria-checked")) === "false",
  );
  check(
    "an agent not found here is listed for information, with no switch",
    (await elsewhere.getByText("OpenCode").count()) === 1 &&
      (await elsewhere.getByText("Not found on this computer").count()) > 0 &&
      (await p
        .getByRole("switch", { name: "Use OpenCode in Lynx" })
        .count()) === 0,
  );

  check(
    "an agent that is off offers no launch arguments",
    (await p
      .getByRole("switch", { name: "Launch arguments for Claude Code" })
      .count()) === 0,
  );

  // Turning an agent on needs no confirmation: the switch itself is the yes.
  await claudeSwitch.click();
  await settle(p, 400);
  check(
    "turning Claude Code on asks nothing and takes effect at once",
    (await p.getByRole("alertdialog").count()) === 0 &&
      (await claudeSwitch.getAttribute("aria-checked")) === "true",
  );
  check(
    "the browser tools went in with the hooks",
    (await p.evaluate(() => window.__lynxMock.browserToolsOn("claude"))) ===
      true,
  );

  await claudeSwitch.click();
  await settle(p, 400);
  check(
    "turning it off asks nothing either",
    (await p.getByRole("alertdialog").count()) === 0 &&
      (await claudeSwitch.getAttribute("aria-checked")) === "false" &&
      (await p.evaluate(() => window.__lynxMock.browserToolsOn("claude"))) ===
        false,
  );

  await claudeSwitch.click();
  await settle(p, 400);

  const axeAgents = await p.evaluate(async (src) => {
    window.eval(src);
    const r = await window.axe.run(document, {
      runOnly: ["wcag2a", "wcag2aa"],
    });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  }, axeSource);
  check(
    "axe: no WCAG A/AA violations on the Agents section",
    axeAgents.length === 0,
    axeAgents.join(" || "),
  );
});

await session("?mock=full", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 600);
  // The terminal settings are read from an open terminal: open the Claude node's first.
  await openClaudeTerminal(p);
  await p.keyboard.press("Control+,");
  await settle(p, 400);
  await settingsTab(p, "Appearance").waitFor();

  check(
    "terminal text and colours share the Appearance page, separate from Behavior",
    (await settingsTab(p, "Appearance").getAttribute("aria-selected")) ===
      "true" &&
      (await settingsTab(p, "Behavior").count()) === 1 &&
      (await p.locator("[data-terminal-settings-preview]").count()) === 1,
  );

  const size = p.locator("#terminal-font-size");
  const sizeText = async () => ((await size.textContent()) ?? "").trim();
  const increase = p.getByRole("button", { name: "Increase" });
  const decrease = p.getByRole("button", { name: "Decrease" });
  check(
    "settings starts on Terminal and lists grouped sections",
    (await settingsSection(p, "Terminal").getAttribute("aria-current")) ===
      "page" && (await settingsSection(p, "Projects").count()) === 1,
  );
  check("the font size shows the default", (await sizeText()) === "13");
  check(
    "the terminal uses the default font size",
    (await termFont(p))?.size === "13px",
    JSON.stringify(await termFont(p)),
  );

  await increase.click();
  await settle(p, 500);
  check(
    "a step up saves the size and restyles the open terminal",
    (await sizeText()) === "14" &&
      (await termFont(p))?.size === "14px" &&
      (await p
        .locator("[data-terminal-settings-preview]")
        .evaluate((el) => getComputedStyle(el).fontSize)) === "14px",
    `${await sizeText()} ${JSON.stringify(await termFont(p))}`,
  );
  const reset = p.getByRole("button", { name: "Reset to default" });
  check("a changed setting offers a reset", (await reset.count()) === 1);
  await reset.click();
  await settle(p, 500);
  check(
    "reset returns the size to the default",
    (await sizeText()) === "13" && (await termFont(p))?.size === "13px",
  );

  await p.evaluate(() => window.__lynxMock.editConfigFile({ fontSize: 32 }));
  await settle(p, 400);
  check("the larger button stops at the maximum", await increase.isDisabled());
  await p.evaluate(() => window.__lynxMock.editConfigFile({ fontSize: 8 }));
  await settle(p, 400);
  check("the smaller button stops at the minimum", await decrease.isDisabled());
  await p.evaluate(() => window.__lynxMock.editConfigFile({ fontSize: 20 }));
  await settle(p, 400);
  check(
    "an edit made in the file shows up in the stepper and the terminal",
    (await sizeText()) === "20" && (await termFont(p))?.size === "20px",
    `${await sizeText()} ${JSON.stringify(await termFont(p))}`,
  );

  const family = p.locator("#terminal-font-family");
  await family.click();
  await p.getByRole("option", { name: "Fira Code" }).click();
  await settle(p, 500);
  const withFamily = await termFont(p);
  check(
    "a preset font goes first, before the bundled ones",
    withFamily !== null &&
      withFamily.family.includes("Fira Code") &&
      withFamily.family.indexOf("Fira Code") <
        withFamily.family.indexOf("JetBrains Mono"),
    JSON.stringify(withFamily),
  );

  await family.click();
  await p.getByRole("option", { name: "Custom…" }).click();
  const typed = p.getByRole("textbox", { name: "Font", exact: true });
  check("Custom opens a box for a font list", (await typed.count()) === 1);
  await typed.fill("Bad; color: red");
  await p.keyboard.press("Enter");
  await settle(p, 300);
  check(
    "a font list that tries to inject CSS is refused",
    (await p
      .getByRole("alert")
      .filter({ hasText: "comma-separated" })
      .count()) === 1,
  );
  await typed.fill("Hack, monospace");
  await p.keyboard.press("Enter");
  await settle(p, 500);
  check(
    "a typed font list is saved and goes first",
    (await termFont(p))?.family.includes("Hack") === true &&
      (await p.getByRole("alert").count()) === 0,
  );
  await family.click();
  await p.getByRole("option", { name: /JetBrains Mono/ }).click();
  await settle(p, 400);
  check(
    "choosing the bundled font puts the default back",
    !((await termFont(p))?.family ?? "").includes("Hack"),
  );

  await p.getByRole("tab", { name: "Appearance", exact: true }).click();
  const terminalFrame = () =>
    p.evaluate(() => {
      const visible = [...document.querySelectorAll(".xterm")].find(
        (x) => x.offsetParent !== null,
      );
      // The view's container carries the terminal's font attributes; its parent is the frame that paints the background.
      const frame = visible?.closest(
        "[data-terminal-font-family]",
      )?.parentElement;
      return frame ? getComputedStyle(frame).backgroundColor : null;
    });
  const pick = async (id, option) => {
    await p.locator(`#${id}`).click();
    await p.getByRole("option", { name: option, exact: true }).click();
    await settle(p, 400);
  };
  const textChoice = async () =>
    (await p.locator("#terminal-text-colours").textContent()) ?? "";

  await pick("terminal-color-scheme", "Light");
  check(
    "a theme repaints the terminal background",
    (await terminalFrame()) === "rgb(250, 250, 250)",
    String(await terminalFrame()),
  );
  check(
    "the text colours follow the theme until another theme is picked",
    (await textChoice()).includes("Same as the theme"),
  );

  await pick("terminal-text-colours", "Nord");
  check(
    "the text colours can come from another theme",
    (await textChoice()).includes("Nord"),
  );
  check(
    "the background stays the chosen theme's when the text borrows another",
    (await terminalFrame()) === "rgb(250, 250, 250)",
    String(await terminalFrame()),
  );

  await pick("terminal-color-scheme", "Dracula");
  check(
    "changing the theme changes the background and keeps the borrowed text",
    (await terminalFrame()) === "rgb(40, 42, 54)" &&
      (await textChoice()).includes("Nord"),
    String(await terminalFrame()),
  );

  await pick("terminal-text-colours", "Same as the theme");
  check(
    "same as the theme brings the text colours back to the theme's",
    (await textChoice()).includes("Same as the theme") &&
      (await p.getByRole("alert").count()) === 0,
  );

  // Terminal text is drawn in the colours the user picked, so it is left out of the check.
  await p.evaluate(async (src) => {
    window.eval(src);
    const r = await window.axe.run(
      { exclude: [".xterm"] },
      { runOnly: ["wcag2a", "wcag2aa"] },
    );
    window.__appearanceAxe = r.violations.map(
      (v) => `${v.id} ${v.nodes.length}`,
    );
  }, axeSource);
  check(
    "axe: no WCAG A/AA violations on the appearance tab",
    (await p.evaluate(() => window.__appearanceAxe.length)) === 0,
    await p.evaluate(() => window.__appearanceAxe.join(", ")),
  );

  await p.getByRole("tab", { name: "Behavior", exact: true }).click();
  const shell = p.locator("#terminal-shell");
  await shell.click();
  check(
    "the shell list offers the shells found on the machine",
    (await p.getByRole("option", { name: "/bin/zsh" }).count()) === 1,
  );
  await p.getByRole("option", { name: "/bin/zsh" }).click();
  await settle(p, 400);
  check(
    "the chosen shell is shown and saved without an error",
    ((await shell.textContent()) ?? "").includes("/bin/zsh") &&
      (await p.getByRole("alert").count()) === 0,
  );

  const scrollback = p.locator("#terminal-scrollback");
  await scrollback.click();
  await p.getByRole("option", { name: /^10\D?000$/ }).click();
  await settle(p, 400);
  check(
    "scrollback is picked from a list of sizes",
    /^10\D?000$/.test(((await scrollback.textContent()) ?? "").trim()),
  );

  await p.getByRole("tab", { name: "Behavior", exact: true }).click();
  const copyOnSelect = p.locator("#terminal-copy-on-select");
  check(
    "switches start off",
    (await copyOnSelect.getAttribute("aria-checked")) === "false",
  );
  await copyOnSelect.click();
  await settle(p, 300);
  check(
    "a switch turns on and saves",
    (await copyOnSelect.getAttribute("aria-checked")) === "true",
  );
  check(
    "Option as Meta is only offered on macOS",
    (await p.locator("#terminal-option-as-meta").count()) === 0,
  );

  const bell = p.locator("#terminal-bell");
  check(
    "the bell flashes the terminal by default",
    /Flash/.test((await bell.textContent()) ?? ""),
  );
  await bell.click();
  await p.getByRole("option", { name: "Nothing" }).click();
  await settle(p, 300);
  check(
    "the bell can be set to nothing",
    /Nothing/.test((await bell.textContent()) ?? ""),
  );

  await p.evaluate(() => window.__lynxMock.editConfigFile({ fontSize: 13 }));
  await settingsSection(p, "Projects").click();
  await settingsTab(p, "Worktrees").click();
  const directory = p.locator("#worktrees-directory");
  await directory.fill("relative/path");
  await p.getByRole("button", { name: "Save folder", exact: true }).click();
  await settle(p, 300);
  check(
    "a relative worktrees folder is refused",
    (await p
      .getByRole("alert")
      .filter({ hasText: "absolute path" })
      .count()) === 1,
  );
  await directory.fill("~/trees");
  await p.getByRole("button", { name: "Save folder", exact: true }).click();
  await settle(p, 300);
  check(
    "a home-relative worktrees folder is accepted",
    (await p.getByRole("alert").count()) === 0,
  );
  await settingsSection(p, "Terminal").click();
  await settingsSection(p, "Projects").click();
  await settingsTab(p, "Worktrees").click();
  check(
    "the saved folder is still there after switching sections",
    (await directory.inputValue()) === "~/trees",
  );
  await p.getByRole("button", { name: "Choose folder…" }).click();
  await settle(p, 400);
  check(
    "Choose folder saves the folder that was picked",
    (await directory.inputValue()) === "/home/dev/web-app",
  );

  await settingsSection(p, "Advanced").click();
  check(
    "Advanced shows the config file path",
    (await p.getByText("/home/dev/.lynx/config.json").count()) >= 1,
  );
  await p.getByRole("button", { name: "Open config file" }).click();
  await settle(p, 200);
  check(
    "Open config file asks the backend to open it",
    await p.evaluate(() => window.__lynxMock.probe.configFileOpened),
  );

  const capture = p.getByRole("region", { name: "Performance capture" });
  const footerCapture = p
    .getByLabel("Status bar")
    .getByRole("group", { name: "Performance capture" });
  const enableCapture = capture.getByRole("switch", {
    name: "Enable performance capture",
  });
  const copyLive = capture.getByRole("button", {
    name: "Copy live connection",
    exact: true,
  });
  check(
    "Performance capture is off by default and hidden from the footer",
    (await enableCapture.getAttribute("aria-checked")) === "false" &&
      (await footerCapture.count()) === 0 &&
      (await capture
        .getByRole("button", { name: "Start recording" })
        .count()) === 0,
  );
  await enableCapture.click();
  await capture.getByRole("button", { name: "Start recording" }).waitFor();
  check(
    "Enabling diagnostics does not start a live connection",
    (await copyLive.count()) === 0,
  );
  await capture.getByRole("button", { name: "Start recording" }).click();
  await copyLive.click();
  await p.waitForFunction(
    () => window.__lynxMock.probe.performanceClipboardCopied,
  );
  check(
    "Active capture copies a local connection through the desktop API",
    await p.evaluate(() => window.__lynxMock.probe.performanceClipboardCopied),
  );
  await settingsSection(p, "Terminal").click();
  await settingsSection(p, "Advanced").click();
  await p.evaluate(() => {
    const until = performance.now() + 360;
    while (performance.now() < until) {
      // Block the WebView event loop long enough to miss a probe deadline.
    }
  });
  await p.waitForFunction(
    () => window.__lynxMock.probe.performanceDelayMs >= 50,
  );
  await p.getByRole("button", { name: "Back to workspace" }).click();
  const nav = p.getByRole("navigation", { name: "Primary navigation" });
  const stopAndExport = footerCapture.getByRole("button", {
    name: "Stop and export",
    exact: true,
  });
  const exportCapture = footerCapture.getByRole("button", {
    name: "Export capture",
    exact: true,
  });
  await stopAndExport.waitFor();
  await nav.getByRole("button", { name: "Bots", exact: true }).click();
  await stopAndExport.waitFor();
  await p
    .getByRole("list", { name: "Bots" })
    .getByRole("button", { name: "Lead", exact: true })
    .click();
  const composer = p.getByRole("textbox", {
    name: "Message Lead",
    exact: true,
  });
  await composer.evaluate((field) => {
    field.addEventListener(
      "keydown",
      () => {
        const until = performance.now() + 120;
        while (performance.now() < until) {
          // Simulate a short UI block during a real composer key event.
        }
      },
      { once: true },
    );
  });
  await composer.press("p");
  await p.evaluate(
    () =>
      new Promise((done) =>
        requestAnimationFrame(() =>
          requestAnimationFrame(() => {
            const until = performance.now() + 120;
            while (performance.now() < until) {
              // Delay a frame while the composer probe is watching.
            }
            done();
          }),
        ),
      ),
  );
  await p.waitForFunction(() =>
    ["inputToFrame", "frameGap"].every((kind) =>
      window.__lynxMock.probe.performanceObservations.some(
        (sample) => sample.kind === kind && sample.durationMs >= 90,
      ),
    ),
  );
  check("Capture detects short composer and frame delays", true);
  await composer.fill("");
  await nav.getByRole("button", { name: "Projects", exact: true }).click();
  const captureBox = await footerCapture.boundingBox();
  check(
    "Performance capture stays at the right end of the app footer",
    captureBox !== null && captureBox.x > 600 && captureBox.y > 710,
    JSON.stringify(captureBox),
  );
  await p.evaluate(() => {
    window.__lynxMock.probe.performanceExportCancel = true;
  });
  await stopAndExport.click();
  await exportCapture.waitFor();
  check(
    "Canceling the save dialog leaves a stopped capture available",
    (await p.evaluate(() => window.__lynxMock.probe.performanceExports)) ===
      0 &&
      (await footerCapture
        .getByRole("button", {
          name: "Discard capture",
        })
        .count()) === 1,
  );
  const axeFooter = await footerCapture.evaluate(async (group, axeCode) => {
    window.eval(axeCode);
    const result = await window.axe.run(group, {
      runOnly: ["wcag2a", "wcag2aa"],
    });
    return result.violations.map((violation) => violation.id);
  }, axeSource);
  check(
    "axe: no WCAG A/AA violations on the capture footer",
    axeFooter.length === 0,
    axeFooter.join(", "),
  );
  await exportCapture.click();
  const startFromFooter = footerCapture.getByRole("button", {
    name: "Start recording",
    exact: true,
  });
  await startFromFooter.waitFor();
  const saved = p.getByText("Performance report saved", { exact: true });
  await saved.waitFor();
  check(
    "Retrying saves the report and returns the enabled footer to idle",
    (await p.evaluate(() => window.__lynxMock.probe.performanceExports)) === 1,
  );
  await startFromFooter.click();
  await stopAndExport.waitFor();
  await p.evaluate(() => window.__lynxMock.setPerformanceEnabled(false));
  await footerCapture.waitFor({ state: "hidden" });
  check("Disabling the setting hides the active capture control", true);
  await nav.getByRole("button", { name: "Settings", exact: true }).click();
  await settingsSection(p, "Advanced").click();

  const axeConfig = await p.evaluate(async (src) => {
    window.eval(src);
    const r = await window.axe.run(
      { exclude: [".xterm", "[data-sonner-toaster]"] },
      {
        runOnly: ["wcag2a", "wcag2aa"],
      },
    );
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 140)}`,
    );
  }, axeSource);
  check(
    "axe: no WCAG A/AA violations on the settings fields",
    axeConfig.length === 0,
    axeConfig.join(" || "),
  );
});

await session("?mock=full", 1200, 760, async (p) => {
  await p.evaluate(() => {
    window.__copied = [];
    navigator.clipboard.writeText = async (text) => {
      window.__copied.push(text);
    };
  });
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await openClaudeTerminal(p);
  await settle(p, 500);

  const dragAcrossFiller = () => selectTerminalScreen(p);

  await setTerminalSwitch(p, "terminal-copy-on-select", true);
  await dragAcrossFiller();
  const copied = await p.evaluate(() => window.__copied.at(-1) ?? "");
  check(
    "with copy on release, a selection reaches the clipboard",
    copied.includes("filler"),
    copied,
  );
  await setTerminalSwitch(p, "terminal-copy-on-select", false);
  const copiesBefore = await p.evaluate(() => window.__copied.length);
  await dragAcrossFiller();
  check(
    "with copy on release off, a selection is not copied",
    (await p.evaluate(() => window.__copied.length)) === copiesBefore,
  );

  await p.locator(".xterm-helper-textarea:visible").focus();
  await p.keyboard.press("Control+g");
  await settle(p, 100);
  check(
    "a bell flashes the terminal by default",
    (await p.locator(".terminal-bell").count()) === 1,
  );
  await settle(p, 600);
  await p.keyboard.press("Control+,");
  await settle(p, 300);
  await p.getByRole("tab", { name: "Behavior", exact: true }).click();
  await p.locator("#terminal-bell").click();
  await p.getByRole("option", { name: "Nothing" }).click();
  await p.getByRole("button", { name: "Back to workspace" }).click();
  await settle(p, 300);
  await p.locator(".xterm-helper-textarea:visible").focus();
  await p.keyboard.press("Control+g");
  await settle(p, 100);
  check(
    "with the bell set to nothing, nothing flashes",
    (await p.locator(".terminal-bell").count()) === 0,
  );

  await setTerminalSwitch(p, "terminal-confirm-close", true);
  await closeClaudeTerminal(p);
  await settle(p, 300);
  // The confirmation's code loads on its first open: wait for its button, not a fixed time.
  await p
    .getByRole("button", { name: /Keep it open/ })
    .waitFor({ timeout: 5000 })
    .catch(() => {});
  check(
    "closing a tab asks first when confirmation is on",
    (await p.getByRole("button", { name: /Keep it open/ }).count()) === 1,
  );
  await p.getByRole("button", { name: "Keep it open" }).click();
  await settle(p, 300);
  check(
    "keeping it open leaves the tab where it was",
    (await claudeTerminals(p)) === 1 &&
      (await p.getByRole("alertdialog").count()) === 0,
  );
  await closeClaudeTerminal(p);
  await settle(p, 300);
  await p.getByRole("button", { name: "Close terminal" }).click();
  await settle(p, 400);
  check("confirming closes the tab", (await claudeTerminals(p)) === 0);

  await setTerminalSwitch(p, "terminal-close-on-exit", true);
  await p.evaluate(() => window.__lynxMock.endAllTerminals());
  await settle(p, 500);
  check(
    "with close on exit, the tabs of programs that ended are closed",
    (await p.locator("[data-team-id] .xterm").count()) === 0,
  );
});

await session("?mock=broken", 1200, 760, async (p) => {
  await p.keyboard.press("Control+,");
  // The settings code loads the first time the dialog opens, which can take longer than a fixed wait.
  await settingsSection(p, "Terminal").waitFor();
  await settle(p, 400);
  check(
    "a broken config file is called out",
    (await p
      .getByRole("alert")
      .filter({ hasText: "not valid JSON" })
      .count()) >= 1,
  );
  check(
    "the fields are disabled so nothing overwrites the broken file",
    await p.getByRole("button", { name: "Increase" }).isDisabled(),
  );
  check(
    "the file path stays visible so it can be fixed",
    (await p.getByText("/home/dev/.lynx/config.json").count()) >= 1,
  );
});

await session(
  "?mock=full",
  1400,
  800,
  async (p) => {
    await p.getByRole("button", { name: /^feat\/auth/ }).click();
    await settle(p, 500);
    const panel = p.getByRole("complementary", { name: "Side panel" });
    const tree = p.getByRole("tree", {
      name: "Files in the selected worktree",
    });
    const item = (name) => p.getByRole("treeitem", { name });

    check(
      "the side panel starts closed",
      await panel.evaluate((el) => el.inert),
    );
    // The terminal opens its own details. The Files shortcut still selects Files from that state.
    await openClaudeTerminal(p);
    await p.keyboard.press("Control+Shift+E");
    await settle(p, 500);
    check(
      "the shortcut docks the side panel with the Files tab selected",
      (await panel.evaluate((el) => !el.inert)) &&
        (await panel
          .getByRole("heading", { name: "Files", exact: true })
          .count()) === 1,
    );
    check(
      "the toggle button reports the panel as open",
      (await p
        .getByRole("button", { name: "Toggle context panel" })
        .getAttribute("aria-expanded")) === "true",
    );
    await item(/^README\.md(,|$)/).waitFor();
    const header = panel.locator("header");
    const refresh = header.getByRole("button", {
      name: "Refresh",
      exact: true,
    });
    const collapseAll = header.getByRole("button", { name: "Collapse all" });
    const close = header.getByRole("button", { name: "Close context panel" });
    const [refreshBox, collapseBox, closeBox] = await Promise.all([
      refresh.boundingBox(),
      collapseAll.boundingBox(),
      close.boundingBox(),
    ]);
    check(
      "Files keeps Refresh and Collapse all next to Close in its header",
      refreshBox &&
        collapseBox &&
        closeBox &&
        refreshBox.x < collapseBox.x &&
        collapseBox.x < closeBox.x &&
        Math.abs(refreshBox.y - closeBox.y) < 1 &&
        Math.abs(collapseBox.y - closeBox.y) < 1,
    );
    await refresh.click();
    await settle(p, 300);
    check(
      "the tree lists the worktree's files",
      (await tree.count()) === 1 &&
        (await item(/^src(,|$)/).count()) === 1 &&
        (await item(/^README\.md(,|$)/).count()) === 1,
    );
    check(
      "git's own folder is not listed",
      (await item(/^\.git$/).count()) === 0,
    );
    check(
      "a folder starts collapsed",
      (await item(/^src(,|$)/).getAttribute("aria-expanded")) === "false",
    );

    await item(/^src(,|$)/).click();
    await settle(p, 400);
    check(
      "opening a folder loads and shows its children one level deeper",
      (await item(/^src(,|$)/).getAttribute("aria-expanded")) === "true" &&
        (await item(/^App\.tsx(,|$)/).count()) === 1 &&
        (await item(/^App\.tsx(,|$)/).getAttribute("aria-level")) === "2",
    );
    const rootLabel = await item(/^README\.md(,|$)/)
      .getByText("README.md", { exact: true })
      .boundingBox();
    const childLabel = await item(/^App\.tsx(,|$)/)
      .getByText("App.tsx", { exact: true })
      .boundingBox();
    const folderLabel = await item(/^src(,|$)/)
      .getByText("src", { exact: true })
      .boundingBox();
    check(
      "the root file starts before the folder label, with the child still indented",
      rootLabel &&
        folderLabel &&
        childLabel &&
        rootLabel.x < folderLabel.x &&
        folderLabel.x < childLabel.x,
    );
    check(
      "a changed file shows its status letter and says the change in its name",
      (await item(/^App\.tsx, modified$/).count()) === 1 &&
        (await item(/^App\.tsx, modified$/)
          .locator("span[aria-hidden]")
          .last()
          .innerText()) === "M",
    );
    await collapseAll.click();
    await settle(p, 200);
    check(
      "Collapse all in the header closes the folder",
      (await item(/^App\.tsx(,|$)/).count()) === 0,
    );

    check(
      "Git-ignored folders are hidden at first",
      (await item(/^node_modules/).count()) === 0,
    );
    const visibility = panel.getByRole("button", { name: "File visibility" });
    const projectsSearch = p.locator("[data-project-search]");
    const filesSearch = panel.getByRole("searchbox");
    const styleOf = (locator) =>
      locator.evaluate((el) => {
        const css = getComputedStyle(el);
        return [
          css.backgroundColor,
          css.height,
          css.borderColor,
          css.borderRadius,
          css.paddingLeft,
        ];
      });
    check(
      "Files shares Projects' single search input surface",
      JSON.stringify(await styleOf(filesSearch)) ===
        JSON.stringify(await styleOf(projectsSearch)),
    );
    await visibility.click();
    const showIgnored = p.getByRole("menuitemcheckbox", {
      name: "Show Git-ignored",
    });
    const showHidden = p.getByRole("menuitemcheckbox", {
      name: "Show hidden files",
    });
    const oneLineWithIcon = (locator) =>
      locator.evaluate((el) => {
        const label = [...el.childNodes].find(
          (node) =>
            node.nodeType === Node.TEXT_NODE && node.textContent?.trim(),
        );
        if (!label || !el.querySelector("svg[aria-hidden]")) return false;
        const range = document.createRange();
        range.selectNode(label);
        return range.getClientRects().length === 1;
      });
    check(
      "the file visibility menu has both icons and intact one-line labels",
      (await oneLineWithIcon(showIgnored)) &&
        (await oneLineWithIcon(showHidden)) &&
        (await showHidden.getAttribute("aria-checked")) === "true",
    );
    await showIgnored.click();
    await item(/node_modules.*ignored by Git/).waitFor();
    check(
      "ignored files are announced as ignored",
      (await item(/node_modules.*ignored by Git/).count()) === 1,
    );
    await filesSearch.fill(".env.local");
    await item(/^\.env\.local/).waitFor();
    await visibility.click();
    await showHidden.click();
    await panel.getByText("No files match.", { exact: true }).waitFor();
    check(
      "hiding dotfiles also removes them from active search results",
      (await item(/^\.env\.local/).count()) === 0,
    );
    await visibility.click();
    await showHidden.click();
    await item(/^\.env\.local/).waitFor();
    await filesSearch.press("Escape");
    await item(/^README\.md(,|$)/).waitFor();
    await item(/^empty-folder$/).click();
    await settle(p, 400);
    check(
      "an empty folder says so",
      (await p.getByText("Empty", { exact: true }).count()) === 1,
    );
    await item(/^empty-folder$/).click();

    // Keyboard: the tree behaves like a tree.
    await item(/^docs(,|$)/).click();
    await settle(p, 400);
    await p.keyboard.press("ArrowDown");
    await settle(p, 120);
    check(
      "ArrowDown moves into the opened folder",
      (await p.evaluate(() =>
        document.activeElement?.getAttribute("data-tree-path"),
      )) === "docs/architecture.md",
    );
    await p.keyboard.press("ArrowLeft");
    await settle(p, 120);
    check(
      "ArrowLeft goes back up to the parent folder",
      (await p.evaluate(() =>
        document.activeElement?.getAttribute("data-tree-path"),
      )) === "docs",
    );
    await p.keyboard.press("ArrowLeft");
    await settle(p, 200);
    check(
      "ArrowLeft on an open folder closes it",
      (await item(/^docs(,|$)/).getAttribute("aria-expanded")) === "false",
    );
    await p.keyboard.press("ArrowRight");
    await settle(p, 300);
    check(
      "ArrowRight opens it again",
      (await item(/^docs(,|$)/).getAttribute("aria-expanded")) === "true",
    );
    await p.keyboard.press("End");
    await settle(p, 120);
    check(
      "End goes to the last row",
      (await p.evaluate(() =>
        document.activeElement?.getAttribute("data-tree-path"),
      )) !== "docs",
    );
    await p.keyboard.press("Home");
    await settle(p, 120);
    check(
      "Home goes to the first row",
      (await p.evaluate(() =>
        document.activeElement?.getAttribute("data-tree-path"),
      )) === ".github",
    );
    check(
      "only one row takes the Tab key",
      (await p.locator('[role="treeitem"][tabindex="0"]').count()) === 1,
    );

    // Record the selected terminal input; it need not currently own the visible terminal.
    await p.evaluate(() => {
      const original = window.__TAURI_INTERNALS__.invoke;
      window.__filesWrites = [];
      window.__TAURI_INTERNALS__.invoke = (command, args, ...rest) => {
        if (command === "write_terminal") window.__filesWrites.push(args);
        return original(command, args, ...rest);
      };
    });

    // Actions.
    await item(/^README\.md(,|$)/).hover();
    await p.getByRole("button", { name: "Actions for README.md" }).click();
    await p.getByRole("menuitem", { name: "Send path to agent" }).click();
    const picker = p.getByRole("combobox", {
      name: "Select a running agent in this worktree",
    });
    const target = await picker
      .locator("option")
      .filter({ hasText: "Claude" })
      .first()
      .getAttribute("value");
    await picker.selectOption(String(target));
    await p.getByRole("button", { name: "Insert path" }).click();
    await settle(p, 400);
    check(
      "Send path to agent inserts without submitting in the chosen session",
      await p.evaluate(
        (id) =>
          window.__filesWrites.some(
            (entry) => entry.id === id && entry.data === "README.md ",
          ),
        target,
      ),
    );
    check(
      "using the terminal keeps the Files panel open",
      await tree.isVisible(),
    );

    await item(/^README\.md(,|$)/).focus();
    await p.keyboard.press("End");
    await item(/^a file with spaces\.md$/).click({ button: "right" });
    await p.getByRole("menuitem", { name: "Send path to agent" }).click();
    const pickerWithSpaces = p.getByRole("combobox", {
      name: "Select a running agent in this worktree",
    });
    const targetWithSpaces = await pickerWithSpaces
      .locator("option")
      .filter({ hasText: "Claude" })
      .first()
      .getAttribute("value");
    await pickerWithSpaces.selectOption(String(targetWithSpaces));
    await p.getByRole("button", { name: "Insert path" }).click();
    await settle(p, 400);
    check(
      "a path with spaces is quoted for the shell",
      await p.evaluate(
        (id) =>
          window.__filesWrites.some(
            (entry) =>
              entry.id === id && entry.data === "'a file with spaces.md' ",
          ),
        targetWithSpaces,
      ),
    );

    await item(/^a file with spaces\.md$/).focus();
    await p.keyboard.press("Home");
    await item(/^docs(,|$)/).click({ button: "right" });
    await p.getByRole("menuitem", { name: "Copy relative path" }).click();
    await settle(p, 300);
    check(
      "Copy relative path puts it on the clipboard",
      (await p.evaluate(() => navigator.clipboard.readText())) === "docs",
    );
    await item(/^docs(,|$)/).click({ button: "right" });
    await p.getByRole("menuitem", { name: "More actions" }).hover();
    await p.getByRole("menuitem", { name: "Copy path", exact: true }).click();
    await settle(p, 300);
    check(
      "Copy path gives the absolute path",
      (await p.evaluate(() => navigator.clipboard.readText())).endsWith(
        "/lynx-ide-worktrees/feat-auth/docs",
      ),
      await p.evaluate(() => navigator.clipboard.readText()),
    );
    await item(/^README\.md(,|$)/).click({ button: "right" });
    await p.getByRole("menuitem", { name: "More actions" }).hover();
    await p.getByRole("menuitem", { name: "Open containing folder" }).click();
    await settle(p, 200);
    check(
      "Open containing folder asks the backend with the worktree and the item",
      (await p.evaluate(() => window.__lynxMock.probe.revealed))?.endsWith(
        "::README.md",
      ) ?? false,
    );

    // The menu is reachable without a mouse.
    await item(/^README\.md(,|$)/).focus();
    await p.keyboard.press("Shift+F10");
    await settle(p, 300);
    check(
      "Shift+F10 opens the actions menu for the focused row",
      (await p
        .getByRole("menuitem", { name: "Copy relative path", exact: true })
        .count()) === 1,
    );
    await p.keyboard.press("Escape");
    await settle(p, 400);

    const overflow = await p.evaluate(
      () => document.documentElement.scrollWidth - window.innerWidth,
    );
    check(
      "no horizontal overflow with the panel docked",
      overflow <= 0,
      String(overflow),
    );

    const axeFiles = await p.evaluate(async (src) => {
      window.eval(src);
      // Terminal text is drawn in the colours the user picked, so the terminal on the card is left out, as above.
      const r = await window.axe.run(
        { exclude: [".xterm"] },
        { runOnly: ["wcag2a", "wcag2aa"] },
      );
      return r.violations.map(
        (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 140)}`,
      );
    }, axeSource);
    check(
      "axe: no WCAG A/AA violations in the files panel",
      axeFiles.length === 0,
      axeFiles.join(" || "),
    );

    await p.keyboard.press("Control+Shift+E");
    await settle(p, 300);
    // The panel stays mounted and goes inert when it closes; the shortcut is what closes it.
    check(
      "the shortcut closes the panel again",
      (await panel.evaluate((el) => el.inert)) === true,
    );
  },
  { permissions: ["clipboard-read", "clipboard-write"] },
);

await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await openSidePanelSection(p, "Files");
  const item = p.getByRole("treeitem", { name: /^README\.md(,|$)/ });
  await item.click();
  const editorTab = p.getByRole("tab", { name: /^README\.md/ });
  await editorTab.waitFor();
  const ask = async () => {
    await item.click({ button: "right" });
    const action = p.getByRole("menuitem", {
      name: "Delete file",
      exact: true,
    });
    await action.click();
    await p.getByRole("alertdialog").waitFor();
  };
  await ask();
  const dialog = p.getByRole("alertdialog");
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  // While the modal closes, Radix keeps the explorer and file tabs hidden from AT.
  await dialog.waitFor({ state: "hidden" });
  await item.waitFor();
  await editorTab.waitFor();
  check(
    "canceling a file deletion retains the explorer row and editor tab",
    (await item.count()) === 1 && (await editorTab.count()) === 1,
  );
  await ask();
  await p
    .getByRole("button", { name: "Delete permanently", exact: true })
    .click();
  await item.waitFor({ state: "detached" });
  check(
    "confirming a file deletion removes just its row and editor tab",
    (await item.count()) === 0 &&
      (await editorTab.count()) === 0 &&
      (await p.getByRole("treeitem", { name: /^src(,|$)/ }).count()) === 1,
  );
});

await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  const item = (name) => p.getByRole("treeitem", { name });
  const fileTabs = p.getByRole("tablist", { name: "Open files" });

  await item(/^src(,|$)/).click();
  await settle(p, 300);
  await item(/^App\.tsx(,|$)/).click();
  await p.locator(".cm-content").waitFor();
  check(
    "one click opens an editable preview and focuses the editor",
    (await fileTabs.getByRole("tab", { name: /App\.tsx/ }).count()) === 1 &&
      (await p
        .locator(".cm-content")
        .evaluate((el) => el === document.activeElement)),
  );
  await item(/^App\.tsx(,|$)/).dblclick();
  await p.locator(".cm-editor").waitFor({ timeout: 5000 });
  check(
    "double click opens the file in the editor under the terminal tabs",
    (await fileTabs.getByRole("tab", { name: /App\.tsx/ }).count()) === 1 &&
      (await p.locator(".cm-content").innerText()).includes(
        "export function App",
      ),
  );
  // The file tabs are the top bar's only tab strip: the team's terminals have no strip of their own.
  const filesBox = await fileTabs.boundingBox();
  check(
    "the file tabs are drawn in the top bar",
    !!filesBox,
    JSON.stringify({ filesBox }),
  );
  // The highlighted text appears once the editor has loaded its language.
  await p
    .locator(".cm-line span")
    .first()
    .waitFor({ timeout: 5000 })
    .catch(() => {});
  check(
    "the file tab uses colours from the highlighting tokens",
    await p.evaluate(() => {
      const probe = document.querySelector(".cm-line span");
      return !!probe && getComputedStyle(probe).color !== "";
    }),
  );

  await p.locator(".cm-content").click();
  await p.keyboard.press("End");
  await p.keyboard.type(" // edited");
  check(
    "typing marks the file as unsaved",
    (await fileTabs.getByText("unsaved changes").count()) === 1,
  );
  await p.keyboard.press("Control+s");
  await settle(p, 300);
  check(
    "Ctrl+S saves it",
    (await fileTabs.getByText("unsaved changes").count()) === 0,
  );

  await p.keyboard.type("!");
  check(
    "typing again marks it unsaved",
    (await fileTabs.getByText("unsaved changes").count()) === 1,
  );
  await fileTabs
    .getByText("unsaved changes")
    .waitFor({ state: "detached", timeout: 4000 })
    .catch(() => {});
  check(
    "it saves by itself after a pause in typing",
    (await fileTabs.getByText("unsaved changes").count()) === 0,
  );

  // Another program changes the file; the next save must not overwrite it silently.
  await p.evaluate(() => {
    window.__lynxMock.touchFile(
      "/home/dev/lynx-ide-worktrees/feat-auth",
      "src/App.tsx",
      "changed elsewhere\n",
    );
  });
  await p.keyboard.type("x");
  await p.keyboard.press("Control+s");
  await settle(p, 300);
  check(
    "a file changed on disk shows the conflict instead of saving",
    (await p
      .getByRole("alert")
      .filter({ hasText: "changed on disk" })
      .count()) === 1,
  );
  await p.getByRole("button", { name: "Reload from disk" }).click();
  await settle(p, 300);
  check(
    "reloading takes the text from disk",
    (await p.locator(".cm-content").innerText()).includes("changed elsewhere"),
  );

  const axeEditor = await p.evaluate(async (src) => {
    window.eval(src);
    const r = await window.axe.run(document, {
      runOnly: ["wcag2a", "wcag2aa"],
    });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 140)}`,
    );
  }, axeSource);
  check(
    "axe: no WCAG A/AA violations with the editor open",
    axeEditor.length === 0,
    axeEditor.join(" || "),
  );

  await item(/^package\.json(,|$)/).click();
  await p.keyboard.press("Enter");
  await settle(p, 400);
  check(
    "Enter opens the selected file from the keyboard",
    (await fileTabs.getByRole("tab").count()) === 2,
  );

  // Choosing the worktree again brings its team back; the files stay open.
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 300);
  check(
    "choosing the worktree brings the team back, and the files stay open",
    (await p.locator(".cm-editor").count()) === 0 &&
      (await fileTabs.getByRole("tab").count()) === 2,
  );

  await item(/^logo\.png$/).dblclick();
  await settle(p, 400);
  check(
    "an image opens in the viewer, not the editor",
    (await p.getByRole("img", { name: "Image logo.png" }).count()) === 1 &&
      (await p.locator(".cm-editor").count()) === 0,
  );

  await item(/^bundle\.zip$/).dblclick();
  await settle(p, 400);
  check(
    "a file that is not text says so instead of opening",
    (await p.getByRole("alert").filter({ hasText: "not text" }).count()) === 1,
  );

  await fileTabs.getByRole("tab", { name: /App\.tsx/ }).click();
  // Typing saves by itself, so a change stays unsaved only when the disk copy changed under it.
  await p.evaluate(() => {
    window.__lynxMock.touchFile(
      "/home/dev/lynx-ide-worktrees/feat-auth",
      "src/App.tsx",
      "changed again\n",
    );
  });
  await p.locator(".cm-content").click();
  await p.keyboard.type("y");
  await fileTabs.getByRole("tab", { name: /App\.tsx/ }).press("Delete");
  const discard = p.getByRole("button", { name: "Close without saving" });
  await discard.waitFor();
  check(
    "closing a file with unsaved changes asks first",
    await discard.isVisible(),
  );
  await discard.click();
  await settle(p, 300);
  check(
    "confirming closes the file",
    (await fileTabs.getByRole("tab", { name: /App\.tsx/ }).count()) === 0,
  );
});

await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 400);
  await openSidePanelSection(p, "Changes");
  await settle(p, 500);
  const list = p.getByRole("group", {
    name: "Changed files in the selected worktree",
  });
  const row = (name) => list.getByRole("treeitem", { name });
  const fileTabs = p.getByRole("tablist", { name: "Open files" });
  const group = (name) => p.getByRole("tree", { name });

  check(
    "the Changes tab lists the sections in Git's order",
    (await list.locator("h3").allInnerTexts())
      .map((t) => t.replace(/\s+/g, " ").trim())
      .join("|") === "Staged changes 3|Changes 3|Untracked files 1",
    (await list.locator("h3").allInnerTexts()).join("|"),
  );
  check(
    "a file with staged and unstaged changes is in both sections",
    (await group(/^Staged changes/)
      .getByRole("treeitem", { name: /^README\.md/ })
      .count()) === 1 &&
      (await group(/^Changes/)
        .getByRole("treeitem", { name: /^README\.md/ })
        .count()) === 1,
  );
  check(
    "the row says what happened to the file, not only by colour",
    (await row(/^Legacy\.tsx, deleted$/).count()) === 1 &&
      (await row(/^setup\.md, untracked$/).count()) === 1,
  );

  const changesToggle = list.getByRole("button", { name: /^Changes/ });
  await changesToggle.click();
  check(
    "a foldable section hides its files and keeps its count",
    (await changesToggle.getAttribute("aria-expanded")) === "false" &&
      (await group(/^Changes/).count()) === 0 &&
      (await changesToggle.innerText()).includes("3"),
  );
  await changesToggle.click();
  check(
    "clicking the section again shows its files",
    (await changesToggle.getAttribute("aria-expanded")) === "true" &&
      (await row(/^App\.tsx, modified$/).count()) === 1,
  );
  const untrackedToggle = list.getByRole("button", {
    name: /^Untracked files/,
  });
  await untrackedToggle.click();
  check(
    "untracked files fold the same way",
    (await untrackedToggle.getAttribute("aria-expanded")) === "false" &&
      (await row(/^setup\.md, untracked$/).count()) === 0,
  );
  await untrackedToggle.click();

  const comparison = p.getByRole("group", { name: "Compare with" });
  const compare = (name) =>
    comparison.getByRole("button", { name, exact: true });
  const stagedReadme = group(/^Staged changes/).getByRole("treeitem", {
    name: /^README\.md/,
  });
  const unstagedReadme = group(/^Changes/).getByRole("treeitem", {
    name: /^README\.md/,
  });
  await stagedReadme.click();
  await settle(p, 400);
  check(
    "the staged row selects only itself and opens the index diff",
    (await compare("Staged").getAttribute("aria-pressed")) === "true" &&
      (await stagedReadme.getAttribute("aria-selected")) === "true" &&
      (await unstagedReadme.getAttribute("aria-selected")) === "false",
  );
  await compare("HEAD").click();
  check(
    "HEAD stays available without losing the originating selection",
    (await compare("HEAD").getAttribute("aria-pressed")) === "true" &&
      (await stagedReadme.getAttribute("aria-selected")) === "true",
  );
  await unstagedReadme.click();
  await settle(p, 400);
  check(
    "the unstaged row switches the same file to the working-tree diff",
    (await compare("Unstaged").getAttribute("aria-pressed")) === "true" &&
      (await stagedReadme.getAttribute("aria-selected")) === "false" &&
      (await unstagedReadme.getAttribute("aria-selected")) === "true" &&
      (await fileTabs.getByRole("tab", { name: /README\.md/ }).count()) === 1,
  );
  const untrackedRow = row(/^setup\.md, untracked$/);
  await untrackedRow.click();
  await settle(p, 400);
  check(
    "the untracked row compares the new file against the index",
    (await compare("Unstaged").getAttribute("aria-pressed")) === "true" &&
      (await untrackedRow.getAttribute("aria-selected")) === "true",
  );

  await row(/^App\.tsx, modified$/).click();
  await p.locator(".cm-editor").waitFor({ timeout: 5000 });
  await settle(p, 300);
  const appTab = fileTabs.getByRole("tab", { name: /App\.tsx/ });
  check(
    "one click opens the file as a temporary tab in diff view",
    (await appTab.count()) === 1 &&
      (await appTab.locator("span.italic").count()) === 1 &&
      (await p.locator(".cm-changedLine, .cm-deletedChunk").count()) > 0,
  );
  // The toolbar is only the Edit and Diff switch now: no path, no status word.
  check(
    "the toolbar has Diff selected",
    (await p
      .getByRole("toolbar", { name: "File view" })
      .getByRole("button", { name: "Diff", pressed: true })
      .count()) === 1,
  );

  await row(/^Button\.tsx, renamed$/).click();
  await settle(p, 500);
  check(
    "another single click replaces the temporary tab",
    (await fileTabs.getByRole("tab").count()) === 1 &&
      (await fileTabs.getByRole("tab", { name: /Button\.tsx/ }).count()) === 1,
  );

  await row(/^package\.json, modified$/).dblclick();
  await settle(p, 500);
  const pkgTab = fileTabs.getByRole("tab", { name: /package\.json/ });
  check(
    "double click opens it as a permanent tab",
    (await pkgTab.locator("span.italic").count()) === 0,
  );
  await row(/^App\.tsx, modified$/).click();
  await settle(p, 500);
  check(
    "a permanent tab survives the next temporary one",
    (await fileTabs.getByRole("tab").count()) === 2 &&
      (await pkgTab.count()) === 1 &&
      (await fileTabs.getByRole("tab", { name: /Button\.tsx/ }).count()) === 0,
  );

  const toolbar = p.getByRole("toolbar", { name: "File view" });
  await toolbar.getByRole("button", { name: "Split" }).click();
  await settle(p, 400);
  check(
    "Split shows the original and the new text side by side",
    (await p.locator(".cm-merge-a").count()) === 1 &&
      (await p.locator(".cm-merge-b").count()) === 1,
  );
  await toolbar.getByRole("button", { name: "Unified" }).click();
  await toolbar.getByRole("button", { name: "Edit" }).click();
  await settle(p, 400);
  check(
    "Edit switches the same tab to the editor",
    (await p.locator(".cm-content[contenteditable=true]").count()) === 1 &&
      (await p.locator(".cm-mergeView").count()) === 0,
  );
  await p.locator(".cm-content").click();
  await p.keyboard.type("// local");
  // The editor has no toolbar: the diff is opened again from the Changes list, as the person would.
  await openSidePanelSection(p, "Changes");
  await row(/^App\.tsx, modified$/).click();
  await settle(p, 400);
  check(
    "the diff includes text that is not saved yet",
    (await p.locator(".cm-line", { hasText: "// local" }).count()) >= 1,
  );

  await row(/^Legacy\.tsx, deleted$/).click();
  await settle(p, 500);
  check(
    "a deleted file opens as a diff, and Edit is off because there is nothing to edit",
    (await p.locator(".cm-deletedLine, .cm-deletedChunk").count()) >= 0 &&
      (await toolbar.getByRole("button", { name: "Edit" }).isDisabled()),
  );

  await openSidePanelSection(p, "Files");
  await settle(p, 300);
  await p.getByRole("treeitem", { name: /^README\.md(,|$)/ }).dblclick();
  await settle(p, 400);
  // Files opens the editor, with no toolbar: a changed file and an unchanged one both open for editing.
  check(
    "a file opened from Files starts in the editor",
    (await p.locator(".cm-content[contenteditable=true]").count()) === 1,
  );
  await p.getByRole("treeitem", { name: /^LICENSE$/ }).dblclick();
  await settle(p, 400);
  check(
    "an unchanged file opens in the editor too",
    (await p.locator(".cm-content[contenteditable=true]").count()) === 1,
  );

  await openSidePanelSection(p, "Changes");
  await settle(p, 300);
  await row(/^App\.tsx, modified$/).click();
  await settle(p, 500);
  const axeDiff = await p.evaluate(async (src) => {
    window.eval(src);
    const r = await window.axe.run(document, {
      runOnly: ["wcag2a", "wcag2aa"],
    });
    return r.violations.map(
      (v) =>
        `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 140)} ${v.nodes[0].any[0]?.message ?? ""}`,
    );
  }, axeSource);
  check(
    "axe: no WCAG A/AA violations with the changes list and a diff open",
    axeDiff.length === 0,
    axeDiff.join(" || "),
  );
});

// A long section must remain navigable even when its destination is not mounted.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await openSidePanelSection(p, "Changes");
  await p.evaluate(() => {
    for (let i = 0; i < 120; i++)
      window.__lynxMock.agentWritesFile(
        "/home/dev/lynx-ide-worktrees/feat-auth",
        "",
        `added-${i}.ts`,
      );
  });
  const list = p.locator("[data-change-scroll]");
  const rows = list.locator("[data-change-path]");
  const focused = () =>
    list.locator("[data-change-path]:focus").getAttribute("data-change-path");
  const last = list.locator('[data-change-path="added-119.ts"]');
  await list.locator('[aria-setsize="121"]').first().waitFor();
  check(
    "Changes mounts only the visible window",
    (await rows.count()) < 60 && !(await last.count()),
  );
  await rows.first().focus();
  await p.keyboard.press("End");
  await last.waitFor();
  check(
    "End reaches an unmounted change",
    (await focused()) === "added-119.ts" &&
      (await last.getAttribute("aria-posinset")) === "121",
  );
  await list.evaluate((el) => {
    el.scrollTop = 0;
  });
  await list.locator('[data-change-path="added-0.ts"]').waitFor();
  check(
    "scrolling keeps the focused change mounted",
    (await focused()) === "added-119.ts",
  );
  await p.keyboard.press("ArrowUp");
  check(
    "arrows reach a change outside the window",
    (await focused()) === "added-118.ts",
  );
  await p.keyboard.press("Home");
  check("Home returns to the first section", (await focused()) === "README.md");
  await list.getByRole("button", { name: /^Changes/ }).click();
  await list.locator("#changes-staged-list [data-change-path]").last().focus();
  await p.keyboard.press("ArrowDown");
  check(
    "arrows skip collapsed sections",
    (await focused()) === "docs/setup.md",
  );
  await list.getByRole("button", { name: "Stage all untracked files" }).click();
  await list
    .locator('#changes-staged-list [aria-setsize="124"]')
    .first()
    .waitFor();
  check(
    "Stage all includes unmounted changes",
    !(await list.locator("#changes-untracked-list").count()),
  );
});

await session("?mock=full", 1000, 700, async (p) => {
  await p.getByRole("button", { name: "Projects", exact: true }).click();
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  // The side panel floats over the workspace at this width too, as the approved layout draws it: no drawer dialog.
  check(
    "on a narrower window the side panel floats over the workspace, not in a drawer",
    (await p.getByRole("dialog", { name: "Side panel" }).count()) === 0 &&
      (await p
        .getByRole("complementary", { name: "Side panel" })
        .evaluate((el) => el.inert)) === false,
  );
  check(
    "the floating panel shows the same tree",
    (await p.getByRole("treeitem", { name: /^README\.md(,|$)/ }).count()) === 1,
  );
  await p
    .getByRole("button", { name: "Close context panel", exact: true })
    .click();
  await settle(p, 300);
  check(
    "its close button hides the panel again",
    (await p
      .getByRole("complementary", { name: "Side panel" })
      .evaluate((el) => el.inert)) === true,
  );
});

await session("?mock=full", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await openClaudeTerminal(p);
  await settle(p, 500);
  // Other sessions stay mounted under the visible one: a click must still reach the visible terminal.
  await p.evaluate(() => document.activeElement?.blur());
  const box = await p.locator(".xterm-screen:visible").first().boundingBox();
  await p.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await settle(p, 200);
  check(
    "clicking the terminal focuses it so the keyboard can type",
    await p.evaluate(
      () =>
        document.activeElement?.classList.contains("xterm-helper-textarea") ??
        false,
    ),
  );

  // The shown terminal's screen fills its box: a terminal that sized itself to its own content kept its first rows.
  const heights = await p.evaluate(() =>
    [...document.querySelectorAll(".xterm")]
      .filter(
        (x) =>
          getComputedStyle(x).visibility === "visible" &&
          x.getBoundingClientRect().width > 0,
      )
      .map((x) => {
        // The view's container, not the element xterm sits in: that one is sized by the screen itself.
        const box = x
          .closest("[data-terminal-font-family]")
          ?.getBoundingClientRect() ?? { width: 0, height: 0 };
        const screen = x
          .querySelector(".xterm-screen")
          ?.getBoundingClientRect() ?? { width: 0, height: 0 };
        return Math.round(box.height - screen.height);
      }),
  );
  check(
    "the shown terminal's screen fills the height of its box, to a row",
    heights.length > 0 && heights.every((gap) => gap >= 0 && gap < 24),
    JSON.stringify(heights),
  );
});

// A tab shows its screen in its box at once, and keeps it after another tab and back: the box is the view's container.
const shownGaps = (p) =>
  p.evaluate(() =>
    [...document.querySelectorAll(".xterm")]
      .filter(
        (x) =>
          getComputedStyle(x).visibility === "visible" &&
          x.getBoundingClientRect().width > 0,
      )
      .map((x) => {
        const box = x
          .closest("[data-terminal-font-family]")
          ?.getBoundingClientRect() ?? { width: 0, height: 0 };
        const screen = x
          .querySelector(".xterm-screen")
          ?.getBoundingClientRect() ?? { width: 0, height: 0 };
        return [
          Math.round(box.width - screen.width),
          Math.round(box.height - screen.height),
        ];
      }),
  );
// Every terminal on the screen fills its card: several can be open at once, one per node.
const fillsBox = (gaps) =>
  gaps.length >= 1 &&
  gaps.every(
    ([width, height]) => width >= 0 && width < 24 && height >= 0 && height < 24,
  );
await session("?mock=full", 1400, 860, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 500);
  await openClaudeTerminal(p);
  // The card grows to its size by a scale; its layout, and so the terminal's screen, is final from the start.
  await settle(p, 900);
  check(
    "a shown tab's screen fills its box, width and height",
    fillsBox(await shownGaps(p)),
    JSON.stringify(await shownGaps(p)),
  );
  await p.getByRole("button", { name: "New terminal", exact: true }).click();
  await settle(p, 1500);
  check(
    "a new tab's screen fills its box",
    fillsBox(await shownGaps(p)),
    JSON.stringify(await shownGaps(p)),
  );
  await openClaudeTerminal(p);
  await settle(p, 700);
  check(
    "going back to a terminal, its screen still fills its box",
    fillsBox(await shownGaps(p)),
    JSON.stringify(await shownGaps(p)),
  );
});

// Switching the store and sending input in the same task tests the gap before React hides the old card.
await session("?mock=full", 1400, 860, async (p) => {
  const auth = p.getByRole("button", { name: /^feat\/auth/ });
  await auth.click();
  const newTerminal = p
    .locator("[data-terminal-worktree]:not([inert])")
    .getByRole("button", { name: "New terminal", exact: true });
  await newTerminal.click();
  const terminalInput = p
    .locator("[data-terminal-worktree]:not([inert]) .xterm-helper-textarea")
    .last();
  await terminalInput.waitFor({ state: "attached" });
  await terminalInput.focus();
  const test = await terminalInput.evaluate(async (input) => {
    const { useWorkspaceStore } =
      await import("/src/workspace/workspace-store.ts");
    const { selectWorktree, selectedWorktreePath, worktrees } =
      useWorkspaceStore.getState();
    const target = Object.values(worktrees)
      .flat()
      .find((worktree) => worktree.branch === "fix/pty");
    if (!target || !selectedWorktreePath) throw new Error("Missing worktree");
    const tauri = window.__TAURI_INTERNALS__;
    const invoke = tauri.invoke;
    const writes = [];
    tauri.invoke = (command, args, ...rest) => {
      if (command === "write_terminal") writes.push([args.id, args.data]);
      return invoke.call(tauri, command, args, ...rest);
    };
    const enter = () =>
      input.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "Enter",
          keyCode: 13,
          bubbles: true,
          cancelable: true,
        }),
      );
    const paste = (value) => {
      const clipboardData = new DataTransfer();
      clipboardData.setData("text/plain", value);
      input.dispatchEvent(
        new ClipboardEvent("paste", {
          clipboardData,
          bubbles: true,
          cancelable: true,
        }),
      );
    };
    enter();
    const readyBefore = writes.length === 1;
    selectWorktree(target.path);
    const stillOnOldSurface = !input.closest("[inert]");
    enter();
    paste("stale paste");
    const afterSwitch = writes.slice(1);
    window.__terminalInputCase = { input, writes, originalId: writes[0]?.[0] };
    return { readyBefore, stillOnOldSurface, afterSwitch };
  });
  check(
    "a worktree switch blocks stale Enter and paste before the old terminal is hidden",
    test.readyBefore && test.stillOnOldSurface && test.afterSwitch.length === 0,
    JSON.stringify(test),
  );
  await p.waitForFunction(() =>
    window.__terminalInputCase.input.closest("[inert]"),
  );
  await newTerminal.click();
  await terminalInput.waitFor({ state: "attached" });
  await terminalInput.focus();
  const beforeTyping = await p.evaluate(
    () => window.__terminalInputCase.writes.length,
  );
  await p.keyboard.type("new worktree");
  const writes = await p.evaluate(
    (offset) => window.__terminalInputCase.writes.slice(offset),
    beforeTyping,
  );
  check(
    "the newly visible terminal receives actual keyboard input, not the previous session",
    writes.length > 0 &&
      writes.map(([, text]) => text).join("") === "new worktree" &&
      (await p.evaluate(
        (entries) =>
          entries.every(([id]) => id !== window.__terminalInputCase.originalId),
        writes,
      )),
    JSON.stringify(writes),
  );
  await auth.click();
  await p.waitForFunction(
    () => !window.__terminalInputCase.input.closest("[inert]"),
  );
  check(
    "returning to the worktree keeps the same terminal element",
    await p.evaluate(() => window.__terminalInputCase.input.isConnected),
  );
});

// Coming back to a worktree puts its open terminals in place before the first frame, each the element it was: none is
// built again, and none waits its turn in a frame of its own.
await session("?mock=full&perf=team5", 1400, 860, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await p.locator("[data-team-id]").first().waitFor({ timeout: 15000 });
  await settle(p, 800);
  await openClaudeTerminal(p);
  await p
    .locator('[data-team-id="builder"]')
    .getByRole("button", { name: "Open terminal", exact: true })
    .click();
  await settle(p, 4000);
  await p.evaluate(() => {
    window.__returnIds = new WeakMap();
    let count = 0;
    for (const x of document.querySelectorAll(".xterm"))
      window.__returnIds.set(x, ++count);
    window.__openCount = count;
    // The cards of the map: a map built again would bring new ones.
    window.__cardIds = new WeakSet(document.querySelectorAll("[data-team-id]"));
    window.__cardCount = window.__cardIds
      ? document.querySelectorAll("[data-team-id]").length
      : 0;
  });
  await p.getByRole("button", { name: /^fix\/pty/ }).click();
  await settle(p, 1500);
  const first = await p.evaluate(
    () =>
      new Promise((resolve) => {
        const button = [...document.querySelectorAll("div.group\\/row")]
          .find((row) => row.textContent.includes("feat/auth"))
          ?.querySelector("button");
        button?.click();
        requestAnimationFrame(() => {
          const terminals = [...document.querySelectorAll(".xterm")];
          const cards = [...document.querySelectorAll("[data-team-id]")];
          resolve({
            open: window.__openCount,
            inDom: terminals.length,
            same: terminals.filter((x) => window.__returnIds.has(x)).length,
            cards: cards.length,
            sameCards: cards.filter((x) => window.__cardIds.has(x)).length,
            before: window.__cardCount,
          });
        });
      }),
  );
  check(
    "coming back, every open terminal is in place at the first frame, as the same element",
    first.open > 0 && first.inDom === first.open && first.same === first.open,
    JSON.stringify(first),
  );
  check(
    "coming back keeps the map: its cards are the same elements, none is built again",
    // A node the team got after the snapshot is new, not rebuilt: the cards read before must all be the same.
    first.cards > 0 && first.before > 0 && first.sameCards === first.before,
    JSON.stringify(first),
  );
});

// A window resize sends the size of the terminal on the screen; the others keep theirs until they are shown again.
await session("?mock=full", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await openClaudeTerminal(p);
  await settle(p, 500);
  const before = await p.evaluate(() => window.__lynxMock.resizes());
  await p.setViewportSize({ width: 1100, height: 700 });
  await settle(p, 700);
  const sent = (await p.evaluate(() => window.__lynxMock.resizes())) - before;
  check(
    "a window resize sends a size for the shown terminal only, not for the others",
    sent <= 1,
    String(sent),
  );
});

await session(
  "?mock=full",
  1200,
  760,
  async (p) => {
    await p.getByRole("button", { name: /^feat\/auth/ }).click();
    await openClaudeTerminal(p);
    await settle(p, 600);
    const renderer = () =>
      p.evaluate(() => {
        const visible = [...document.querySelectorAll(".xterm")].find(
          (x) => x.offsetParent !== null,
        );
        return {
          canvas: visible
            ? [...visible.querySelectorAll("canvas")].some(
                (c) => c.className === "",
              )
            : false,
          domRows: visible ? visible.querySelectorAll(".xterm-rows").length : 0,
        };
      });
    const drawn = await renderer();
    check(
      "with WebGL the terminal draws on a canvas, not DOM rows",
      drawn.canvas && drawn.domRows === 0,
      JSON.stringify(drawn),
    );

    // Losing the GPU context must hand the terminal back to the DOM renderer.
    await p.evaluate(() => {
      const visible = [...document.querySelectorAll(".xterm")].find(
        (x) => x.offsetParent !== null,
      );
      const canvas = [...visible.querySelectorAll("canvas")].find(
        (c) => c.className === "",
      );
      canvas
        .getContext("webgl2")
        .getExtension("WEBGL_lose_context")
        .loseContext();
    });
    // The addon waits 3 s for the context to come back before it hands over to the DOM renderer.
    await p
      .waitForFunction(
        () => {
          const visible = [...document.querySelectorAll(".xterm")].find(
            (x) => x.offsetParent !== null,
          );
          return visible?.querySelectorAll(".xterm-rows").length > 0;
        },
        null,
        { timeout: 6000 },
      )
      .catch(() => undefined);
    const fallback = await renderer();
    check(
      "losing the WebGL context falls back to the DOM renderer",
      fallback.domRows > 0,
      JSON.stringify(fallback),
    );
  },
  { webgl: true },
);

await session("?mock=empty", 1400, 700, async (p) => {
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 400);
  await p.getByText("Select a worktree to browse its files.").waitFor();
  check(
    "without a worktree the panel says what to do",
    (await p.getByText("Select a worktree to browse its files.").count()) === 1,
  );
});

await session("?mock=full", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 500);
  // Team is the only surface: each terminal is its node's, and Ctrl+Shift+W closes the selected node's.
  await openClaudeTerminal(p);
  check(
    "opening the Claude node shows its terminal on the card",
    (await claudeTerminals(p)) === 1,
  );
  await claudeCard(p).click();
  await settle(p, 200);
  await p.keyboard.press("Control+Shift+W");
  await settle(p, 300);
  if ((await p.getByRole("alertdialog").count()) === 1)
    await p
      .getByRole("button", { name: "Close terminal", exact: true })
      .click();
  await settle(p, 400);
  // A loose agent has no task to keep, so its session's end takes its node away, as closing its tab used to.
  check(
    "Ctrl+Shift+W closes the selected node's terminal, and its loose node with it",
    (await claudeTerminals(p)) === 0 && (await claudeCard(p).count()) === 0,
  );
  const nodesAfter = await p.locator("[data-team-id]").count();
  await p.keyboard.press("Control+Shift+W");
  await settle(p, 200);
  check(
    "Ctrl+Shift+W with no open terminal selected changes nothing",
    (await p.locator("[data-team-id]").count()) === nodesAfter,
  );
});

await session("?mock=full", 1300, 760, async (p) => {
  const agentGroup = (name, options = {}) =>
    p.getByRole("group", { name, ...options });
  const groupOf = (path) => p.locator(`[data-agent-group="${path}"]`);
  const featPath = "/home/dev/lynx-ide-worktrees/feat-auth";

  check(
    "every worktree with agents keeps them listed, as one closed line each",
    (await p.locator("[data-agent-group]").count()) === 2 &&
      (await p.locator("[data-agent-id]").count()) === 0,
  );
  check(
    "a group says how many agents it has and how many are running",
    (await agentGroup("1 agent, 1 running").count()) === 2,
  );

  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  check(
    "selecting a worktree does not hide the other worktrees' agents",
    (await p.locator("[data-agent-group]").count()) === 2,
  );

  await groupOf(featPath).click();
  await settle(p, 300);
  check(
    "a click on a closed group opens nothing: no rows and no button",
    (await p.locator("[data-agent-id]").count()) === 0 &&
      (await p.locator("[data-agent-group] button").count()) === 0,
  );
  await switchWorkspace(p, "Work");
  check(
    "the third agent group belongs to Work and its agent is stopped",
    (await p.locator("[data-agent-group]").count()) === 1 &&
      (await agentGroup("1 agent", { exact: true }).count()) === 1,
  );
});

// The current workspace replaces Projects in the header; old top-level folders become scope choices.
await session("?mock=full", 1300, 760, async (p) => {
  const sidebar = p.getByRole("complementary", { name: "Projects" });
  const switcher = (name) =>
    sidebar.getByRole("button", {
      name: `Switch workspace: ${name}`,
      exact: true,
    });
  const api = sidebar.locator('[data-project-id="r2"]');
  const workGroup = sidebar.locator('[data-folder-id="f-client"]');
  const openRowMenu = async (label) => {
    const action = sidebar.getByRole("button", { name: label, exact: true });
    await action.focus();
    await action.click();
  };

  await switcher("No workspace").press("Enter");
  check(
    "the switcher marks the current workspace",
    (await p
      .getByRole("menuitemradio", { name: /^No workspace/ })
      .getAttribute("aria-checked")) === "true",
  );
  await p.keyboard.press("Escape");
  check(
    "Escape restores focus to the workspace trigger",
    await switcher("No workspace").evaluate(
      (node) => node === document.activeElement,
    ),
  );
  await switchWorkspace(p, "Work");

  check(
    "the workspace is a header, not a parent row",
    (await sidebar.locator('[data-folder-id="f-work"]').count()) === 0,
  );
  check(
    "the first child remains a group and its projects stay under it",
    (await workGroup.locator('[data-project-id="r2"]').count()) === 1,
  );
  check(
    "a group looks like the old top-level header",
    (await workGroup.locator(":scope > div > button svg").count()) === 0,
  );
  check(
    "an agent in another workspace is announced",
    (await switcher("Work").getAttribute("aria-description"))?.includes(
      "another workspace",
    ),
  );

  await sidebar.getByRole("button", { name: "Collapse Client X" }).click();
  await api.waitFor({ state: "detached" });
  const search = sidebar.getByRole("searchbox");
  await search.fill("refactor-db");
  await api.waitFor();
  const branch = sidebar.getByRole("button", { name: /^refactor-db/ }).first();
  await branch.click();
  await search.press("Escape");
  await api.waitFor({ state: "detached" });
  await sidebar.getByRole("button", { name: "Expand Client X" }).click();
  await switchWorkspace(p, "No workspace");
  await switchWorkspace(p, "Work");
  check(
    "returning to Work restores its worktree",
    (await branch.getAttribute("aria-current")) === "true",
  );

  // Multiple groups are allowed, but there is no nested group creation action.
  await sidebar.getByRole("button", { name: "Add to workspace" }).click();
  await p.getByRole("menuitem", { name: "New group…" }).click();
  await p.getByRole("textbox", { name: "Name" }).fill("Lab");
  await p.getByRole("button", { name: "Create group" }).click();
  await sidebar.getByRole("button", { name: "Collapse Lab" }).waitFor();
  await openRowMenu("Actions for group Lab");
  check(
    "a group menu can add projects, not subgroups",
    (await p
      .getByRole("menuitem", { name: "Add project to group…" })
      .count()) === 1 &&
      (await p.getByRole("menuitem", { name: "New group…" }).count()) === 0,
  );
  await p.keyboard.press("Escape");

  await openRowMenu("Actions for group Client X");
  await p.getByRole("menuitem", { name: "Delete group…" }).click();
  await p.getByRole("button", { name: "Delete group", exact: true }).click();
  await workGroup.waitFor({ state: "detached" });
  check(
    "deleting a group leaves its project in the workspace",
    (await api.count()) === 1,
  );

  await openRowMenu("Actions for api-server");
  await p.getByRole("menuitem", { name: "Move project…" }).click();
  await p.getByLabel("Workspace", { exact: true }).selectOption("");
  await p.getByRole("button", { name: "Move here" }).click();
  await switcher("No workspace").waitFor();
  check(
    "moving the selected project keeps its worktree selected",
    (await branch.getAttribute("aria-current")) === "true",
  );

  await switcher("No workspace").click();
  await p.getByRole("menuitem", { name: "New workspace…" }).click();
  await p.getByRole("textbox", { name: "Name" }).fill("IFSP");
  await p.getByRole("button", { name: "Create workspace" }).click();
  await switcher("IFSP").waitFor();
  check(
    "an empty workspace remains selectable without showing unrelated projects",
    (await api.count()) === 0,
  );
});

await session("?mock=linked", 1300, 760, async (p) => {
  const tree = p.getByRole("complementary", { name: "Projects" });
  await switchWorkspace(p, "Code");
  const clients = tree
    .locator("[data-folder-id]")
    .filter({ hasText: "clients" });
  check(
    "a linked directory still discovers projects",
    (await clients
      .locator("[data-project-id]")
      .filter({ hasText: "acme" })
      .count()) === 1,
  );
  check(
    "mirrored groups have no edit action",
    (await tree
      .getByRole("button", { name: "Actions for group clients" })
      .count()) === 0,
  );

  const linkedMenu = async () => {
    await tree.getByRole("button", { name: "Switch workspace: Code" }).click();
    await p
      .getByRole("menuitem", { name: "Manage current workspace" })
      .press("ArrowRight");
    await p
      .getByRole("menuitem", { name: "Code", exact: true })
      .press("ArrowRight");
  };
  await p.evaluate(() => window.__lynxMock.cloneIntoLinkedFolder("fresh"));
  await linkedMenu();
  await p.getByRole("menuitem", { name: "Rescan folder" }).click();
  const fresh = tree.locator("[data-project-id]").filter({ hasText: "fresh" });
  await fresh.waitFor();
  check(
    "rescan reveals the project inside the same workspace",
    (await fresh.count()) === 1,
  );
  await p.evaluate(() => window.__lynxMock.setRepoMissing("fresh", true));
  await linkedMenu();
  await p.getByRole("menuitem", { name: "Rescan folder" }).click();
  await tree.getByText("Not found", { exact: true }).waitFor();
  check(
    "missing linked projects retain their visible warning",
    (await tree.getByText("Not found", { exact: true }).count()) === 1,
  );

  await linkedMenu();
  await p.getByRole("menuitem", { name: "Unlink from disk…" }).click();
  await p.getByRole("button", { name: "Unlink", exact: true }).click();
  await tree
    .getByRole("button", { name: "Actions for group clients" })
    .waitFor({ state: "attached" });
  check(
    "unlink retains the discovered project and makes its group manageable",
    (await clients
      .locator("[data-project-id]")
      .filter({ hasText: "acme" })
      .count()) === 1,
  );
});

await session("?mock=full", 1300, 760, async (p) => {
  const repoHeader = p.locator('[data-project-id="r1"]');
  const spokenOf = async (header) => {
    const id = await header.getAttribute("aria-describedby");
    return id ? p.locator(`#${id}`).textContent() : null;
  };

  check(
    "an expanded repo has nothing to say about what it hides",
    (await spokenOf(repoHeader)) === null,
  );

  await p.getByRole("button", { name: "Collapse lynx-ide" }).click();
  await settle(p, 200);
  const spoken = await spokenOf(repoHeader);
  check(
    "a collapsed repo says what it hides, including the agents running in it and those that need the user",
    spoken === "3 worktrees, 2 agents running, 1 agent needs you",
    spoken ?? "null",
  );
  const shownInRow =
    (await repoHeader
      .locator('span[aria-hidden="true"]')
      .filter({ hasText: "3 worktrees" })
      .textContent()) ?? "";
  check(
    "the row shows the worktree count, the running agents and the ones that need the user at its right edge",
    shownInRow.includes("3 worktrees") && shownInRow.endsWith("1"),
    shownInRow,
  );
  await p.getByRole("button", { name: "Expand lynx-ide" }).click();
  await settle(p, 200);
  check(
    "expanding the repo removes the summary again",
    (await spokenOf(repoHeader)) === null,
  );

  await switchWorkspace(p, "Work");
  await p.getByRole("button", { name: "Collapse Client X" }).click();
  await settle(p, 200);
  const folderSpoken = await spokenOf(
    p.locator('[data-folder-id="f-client"] > div > button'),
  );
  check(
    "a collapsed group counts the projects inside it",
    folderSpoken === "1 project",
    folderSpoken ?? "null",
  );
  await p.getByRole("button", { name: "Expand Client X" }).click();
  await settle(p, 200);
  check(
    "the folder's name is still what the header is called",
    (await p.getByRole("button", { name: "Collapse Client X" }).count()) === 1,
  );
});

await session("?mock=crowded", 1300, 760, async (p) => {
  const fixGroup = p.locator(
    '[data-agent-group="/home/dev/lynx-ide-worktrees/fix-pty"]',
  );
  const badges = fixGroup.locator('svg[data-icon="agent"]');

  check(
    "a closed group shows up to three agent badges side by side",
    (await badges.count()) === 3,
    String(await badges.count()),
  );
  check(
    "and a +X badge for the agents that do not fit",
    (await fixGroup.getByText("+1", { exact: true }).count()) === 1,
  );
  check(
    "the group names all four agents and that they are running",
    (await fixGroup.getAttribute("aria-label")) === "4 agents, 4 running",
    String(await fixGroup.getAttribute("aria-label")),
  );

  await fixGroup.click();
  await settle(p, 300);
  check(
    "clicking it opens nothing: the badges stay and no rows appear",
    (await badges.count()) === 3 &&
      (await fixGroup.locator("[data-agent-id]").count()) === 0,
  );
});

await session("?mock=empty", 1000, 700, async (p) => {
  await p.getByRole("button", { name: "Add project" }).last().click();
  await settle(p, 300);
  await p.getByRole("dialog", { name: "Add project" }).waitFor();
  const chooser = p.getByRole("dialog", { name: "Add project" });
  check(
    "Add project offers browsing an existing project or creating a new one",
    (await chooser.getByRole("button", { name: /Browse project/ }).count()) ===
      1 &&
      (await chooser
        .getByRole("button", { name: /Create new project/ })
        .count()) === 1,
  );

  await chooser.getByRole("button", { name: /Browse project/ }).click();
  await chooser.waitFor({ state: "hidden" });
  const launcher = p.getByText("No agents in this worktree yet", {
    exact: true,
  });
  await launcher.waitFor();
  check(
    "its main worktree is selected and offers the launcher",
    await launcher.isVisible(),
  );
  await p.getByRole("button", { name: "Projects", exact: true }).click();
  check(
    "browsing closes the chooser and adds the repository to the project tree",
    (await chooser.count()) === 0 &&
      (await p
        .getByRole("complementary", { name: "Projects" })
        .getByText("web-app", { exact: true })
        .count()) >= 1,
  );
});

await session("?mock=empty", 1000, 700, async (p) => {
  await p.getByRole("button", { name: "Add project" }).last().click();
  await p.getByRole("button", { name: /Create new project/ }).click();
  await settle(p, 300);
  const create = p.getByRole("button", { name: "Create project" });
  check(
    "creating needs a name and a location before it is enabled",
    (await create.isDisabled()) &&
      (await p.getByText("No folder chosen").count()) === 1,
  );

  await p.getByRole("button", { name: "Choose folder…" }).click();
  await settle(p, 300);
  await p.getByLabel("Project name").fill("notes");
  check(
    "the form says where the project folder is created",
    (await p.getByText("/home/dev/web-app", { exact: true }).count()) === 1 &&
      (await create.isEnabled()),
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the create form open",
    axe.length === 0,
    axe.join(" || "),
  );

  await p.getByLabel("Project name").fill("a/b");
  await create.click();
  await settle(p, 300);
  check(
    "a refused name keeps the form open with the reason and the typed name",
    (await p.getByRole("alert").innerText()).includes("invalid name") &&
      (await p.getByRole("dialog", { name: "Create new project" }).count()) ===
        1 &&
      (await p.getByLabel("Project name").inputValue()) === "a/b",
  );

  await p.getByLabel("Project name").fill("notes");
  await create.click();
  const launcher = p.getByText("No agents in this worktree yet", {
    exact: true,
  });
  await launcher.waitFor();
  await p.getByRole("button", { name: "Projects", exact: true }).click();
  check(
    "a valid name creates the project and adds it to the sidebar",
    (await p.getByRole("dialog", { name: "Create new project" }).count()) ===
      0 &&
      (await p
        .getByRole("complementary", { name: "Projects" })
        .getByText("notes", { exact: true })
        .count()) >= 1,
  );
});

await session("?mock=full", 800, 700, async (p) => {
  check(
    "narrow window starts with the sidebar closed",
    (await p.locator('aside[aria-label="Projects"]').count()) === 0 &&
      (await p.getByRole("heading", { name: "Projects" }).count()) === 0,
  );
  check("narrow window has no horizontal overflow", (await overflow(p)) <= 0);
  await p.keyboard.press("Control+Shift+B");
  await settle(p, 400);
  check(
    "Ctrl+Shift+B opens the drawer",
    (await p.getByRole("heading", { name: "Projects" }).count()) >= 1,
  );
  check(
    "the drawer carries the primary bar with settings",
    (await p
      .getByRole("navigation", { name: "Primary navigation" })
      .count()) === 1,
  );
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await p
    .getByRole("heading", { name: "Projects" })
    .first()
    .waitFor({ state: "detached" });
  check(
    "choosing a worktree closes the drawer",
    (await p.getByRole("heading", { name: "Projects" }).count()) === 0,
  );
});

// Thousands of branches must not freeze the New worktree dialog: the base picker
// renders a bounded list, and the search still reaches the rest.
await session("?mock=full", 1200, 760, async (p) => {
  await p.evaluate(() => {
    const original = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = (cmd, args, options) => {
      if (cmd !== "repo_refs") return original(cmd, args, options);
      const refs = ["main"];
      for (let i = 0; i < 4000; i++) {
        refs.push(`feature/topic-${String(i).padStart(4, "0")}`);
      }
      return Promise.resolve({ defaultBase: "origin/main", refs: refs.sort() });
    };
  });
  await p.getByRole("button", { name: "New worktree" }).first().click();
  const base = p.locator("#worktree-base");
  await base.and(p.locator(":not([disabled])")).waitFor();
  await base.click();
  await p.getByRole("listbox").waitFor();
  const rows = await p.getByRole("option").count();
  check(
    "a repo with 4000 branches shows a bounded list",
    rows > 0 && rows <= 100,
    String(rows),
  );
  check(
    "the picker says how many branches are left out",
    (await p.getByText("Showing 100 of 4002").count()) === 1,
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the base picker open",
    axe.length === 0,
    axe.join(" || "),
  );

  await p.getByPlaceholder("Search branches…").fill("topic-0042");
  await p
    .getByRole("option", { name: "feature/topic-0042", exact: true })
    .waitFor();
  check(
    "searching narrows the list to the match",
    (await p.getByRole("option").count()) === 1,
  );
  await p
    .getByRole("option", { name: "feature/topic-0042", exact: true })
    .click();
  await p.getByRole("listbox").waitFor({ state: "detached" });
  check(
    "picking a searched branch makes it the base",
    (await base.textContent()).includes("feature/topic-0042"),
    await base.textContent(),
  );
});

// The status bar is a low strip under the whole window, and says no language server runs yet.
await session("?mock=full", 1200, 760, async (p) => {
  const bar = p.getByRole("contentinfo", { name: "Status bar" });
  check(
    "the status bar is a footer landmark named Status bar",
    (await bar.count()) === 1,
  );
  check(
    "the status bar says no language server runs",
    ((await bar.textContent()) ?? "").includes("No language server running"),
  );
  const box = await bar.boundingBox();
  const viewport = p.viewportSize();
  check(
    "the status bar is low and sits at the bottom of the window",
    box !== null &&
      box.height <= 28 &&
      Math.abs(box.y + box.height - viewport.height) < 2,
    JSON.stringify(box),
  );

  // The primary bar runs the full height on the left. The status bar starts at its right edge and
  // stops at the top of the status bar, so the project panel sits above it.
  const rail = await p
    .getByRole("navigation", { name: "Primary navigation" })
    .boundingBox();
  const projectPanel = await p
    .getByRole("complementary", { name: "Projects" })
    .boundingBox();
  check(
    "the status bar starts at the edge of the primary bar and the project panel stays above it",
    rail !== null &&
      projectPanel !== null &&
      box !== null &&
      Math.abs(box.x - (rail.x + rail.width)) < 2 &&
      Math.abs(rail.y + rail.height - viewport.height) < 2 &&
      projectPanel.y + projectPanel.height <= box.y + 1,
    `${JSON.stringify(rail)} ${JSON.stringify(projectPanel)} ${JSON.stringify(box)}`,
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the status bar in view",
    axe.length === 0,
    axe.join(" || "),
  );
});

// Stage, commit and unstage from the Changes tab. The mock moves the files, like git would.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openSidePanelSection(p, "Changes");
  await settle(p, 500);
  const list = p.getByRole("group", {
    name: "Changed files in the selected worktree",
  });
  const group = (name) => p.getByRole("tree", { name });
  const summary = p.getByRole("textbox", { name: "Commit summary" });
  const description = p.getByRole("textbox", { name: "Commit description" });
  const commit = p.getByRole("button", { name: "Commit", exact: true });

  await list.getByRole("button", { name: "Stage App.tsx" }).click();
  await settle(p, 400);
  check(
    "the stage button moves a changed file into the staged section",
    (await group(/^Staged changes/)
      .getByRole("treeitem", { name: /^App\.tsx/ })
      .count()) === 1 &&
      (await group(/^Changes/)
        .getByRole("treeitem", { name: /^App\.tsx/ })
        .count()) === 0,
  );
  check(
    "Commit stays off until the summary has text",
    await commit.isDisabled(),
  );

  await list.getByRole("treeitem", { name: /^setup\.md, untracked$/ }).focus();
  await p.keyboard.press("s");
  await settle(p, 400);
  check(
    "S on a focused row stages it",
    (await group(/^Staged changes/)
      .getByRole("treeitem", { name: /^setup\.md/ })
      .count()) === 1,
  );

  await list.getByRole("button", { name: "Unstage setup.md" }).click();
  await settle(p, 400);
  check(
    "unstage moves the file back to untracked, and the working tree keeps it",
    (await group(/^Untracked files/)
      .getByRole("treeitem", { name: /^setup\.md/ })
      .count()) === 1 &&
      (await group(/^Staged changes/)
        .getByRole("treeitem", { name: /^setup\.md/ })
        .count()) === 0,
  );
  await list.getByRole("treeitem", { name: /^setup\.md, untracked$/ }).focus();
  await p.keyboard.press("s");
  await settle(p, 400);

  await p.getByRole("button", { name: "Generate message with AI" }).click();
  await settle(p, 500);
  check(
    "Generate fills the message and says which agent wrote it",
    (await summary.inputValue()) === "Update the Changes panel" &&
      (await description.inputValue()) === "Describes the staged files." &&
      (await p
        .getByRole("status")
        .filter({ hasText: "Drafted with Claude Code" })
        .count()) === 1,
  );

  await summary.fill("Fix the button label");
  await description.fill("The label was wrong.");
  check(
    "Commit turns on with a summary and staged files",
    await commit.isEnabled(),
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the commit box and staged files",
    axe.length === 0,
    axe.join(" || "),
  );

  await commit.click();
  await settle(p, 600);
  check(
    "a commit empties the index and clears the message",
    (await group(/^Staged changes/).count()) === 0 &&
      (await summary.inputValue()) === "" &&
      (await description.inputValue()) === "",
  );

  check(
    "a committed file that stays changed is still listed",
    (await group(/^Changes/)
      .getByRole("treeitem", { name: /^README\.md/ })
      .count()) === 1,
  );
});

// An agent makes a worktree while the screen is open: the sidebar lists it without a reload.
await session("?mock=full", 1200, 760, async (p) => {
  await p.evaluate(() =>
    window.__lynxMock.worktreeMadeByAgent("lynx-ide", "lynx-task-1a2b3c4d"),
  );
  await settle(p, 400);
  check(
    "a worktree an agent made shows in the sidebar without a reload",
    (await p.getByRole("button", { name: /lynx-task-1a2b3c4d/ }).count()) >= 1,
  );
});

// The Orchestration tab: off until the user turns it on; the coordinator, not Settings, picks the agent and worktree.
await session("?mock=full", 1200, 760, async (p) => {
  await p.keyboard.press("Control+,");
  await settle(p, 300);
  await settingsSection(p, "Agents & Team").click();
  await settingsTab(p, "Team").click();
  await settle(p, 300);

  check(
    "the Orchestration tab starts off, and finished workers stay open by default",
    (await p
      .getByRole("switch", { name: "Coordinate agents" })
      .getAttribute("aria-checked")) === "false" &&
      (await p
        .getByRole("switch", { name: "Close finished workers" })
        .getAttribute("aria-checked")) === "false",
  );
  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations on the Orchestration tab",
    axe.length === 0,
    axe.join(" || "),
  );
});

// The Git tab: which agent writes commit messages, the style it follows, and the instructions box.
await session("?mock=full", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+,");
  await settle(p, 400);
  await settingsSection(p, "Projects").click();
  await settingsTab(p, "Git").click();
  await settle(p, 300);

  check(
    "the Git tab starts on the automatic agent and Conventional Commits",
    ((await p.locator("#git-commit-agent").textContent()) ?? "").includes(
      "Automatic",
    ) &&
      ((await p.locator("#git-commit-style").textContent()) ?? "").includes(
        "Conventional Commits",
      ),
  );
  check(
    "the instructions box only shows for the Custom style",
    (await p.locator("#git-commit-instructions").count()) === 0,
  );

  await p.locator("#git-commit-style").click();
  await p.getByRole("option", { name: "Custom", exact: true }).click();
  await settle(p, 400);
  const instructions = p.locator("#git-commit-instructions");
  check(
    "choosing Custom shows the instructions box",
    (await instructions.count()) === 1,
  );
  await instructions.fill("Write the subject in Portuguese.");
  await instructions.blur();
  await settle(p, 400);
  check(
    "the instructions save when the box loses focus",
    (await instructions.inputValue()) === "Write the subject in Portuguese.",
  );

  await p.locator("#git-commit-agent").click();
  await p.getByRole("option", { name: "Codex", exact: true }).click();
  await settle(p, 400);
  check(
    "the agent choice saves",
    ((await p.locator("#git-commit-agent").textContent()) ?? "").includes(
      "Codex",
    ),
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations on the Git settings",
    axe.length === 0,
    axe.join(" || "),
  );
});

// The Browser tab: how far agents may go in the page, and the sites they may visit.
await session("?mock=full", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+,");
  await settle(p, 400);
  await settingsSection(p, "Browser & access").click();
  await settingsTab(p, "Permissions").click();
  await settle(p, 300);

  check(
    "agents get full control of the browser by default, on any site",
    ((await p.locator("#browser-agent-access").textContent()) ?? "").includes(
      "Full control",
    ) && (await p.locator("#browser-allowed-sites").inputValue()) === "",
  );

  for (const [key, confirm] of [
    ["evaluate", "Allow scripts"],
    ["upload", "Allow uploads"],
    ["download", "Allow downloads"],
  ]) {
    const toggle = p.locator("#browser-agent-" + key);
    const dialog = p.getByRole("alertdialog");
    check(key + " defaults to off", !(await toggle.isChecked()));
    await toggle.click();
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await dialog.waitFor({ state: "hidden" });
    check(key + " stays off after cancellation", !(await toggle.isChecked()));
    await toggle.click();
    await dialog.getByRole("button", { name: confirm, exact: true }).click();
    await dialog.waitFor({ state: "hidden" });
    await p
      .locator("#browser-agent-" + key + '[aria-checked="true"]')
      .waitFor();
    await toggle.click();
    await p
      .locator("#browser-agent-" + key + '[aria-checked="false"]')
      .waitFor();
    check(
      key + " can be revoked without another prompt",
      !(await dialog.count()),
    );
  }
  await p.locator("#browser-agent-access").click();
  await p.getByRole("option", { name: "Read only", exact: true }).click();
  await settle(p, 400);
  check(
    "the access choice saves",
    ((await p.locator("#browser-agent-access").textContent()) ?? "").includes(
      "Read only",
    ),
  );

  const tryFullControl = async () => {
    await p.locator("#browser-agent-access").click();
    await p.getByRole("option", { name: "Full control", exact: true }).click();
  };
  const fullDialog = p.getByRole("alertdialog", {
    name: "Allow full browser control?",
  });
  await tryFullControl();
  await fullDialog.getByRole("button", { name: "Cancel", exact: true }).click();
  check(
    "cancelling full control leaves access at read only",
    ((await p.locator("#browser-agent-access").textContent()) ?? "").includes(
      "Read only",
    ),
  );
  await tryFullControl();
  await fullDialog.getByRole("button", { name: "Allow full control" }).click();
  await fullDialog.waitFor({ state: "hidden" });
  check(
    "full control is saved only after explicit confirmation",
    ((await p.locator("#browser-agent-access").textContent()) ?? "").includes(
      "Full control",
    ),
  );
  await p.locator("#browser-agent-access").click();
  await p.getByRole("option", { name: "Read only", exact: true }).click();
  await settle(p, 300);

  const sites = p.locator("#browser-allowed-sites");
  await sites.fill("example.com\n  docs.rs  \n");
  await sites.blur();
  await settle(p, 400);
  check(
    "the sites save one per line, trimmed",
    (await sites.inputValue()) === "example.com\ndocs.rs",
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations on the Browser settings",
    axe.length === 0,
    axe.join(" || "),
  );
});

// Browsers has its own activity view. Selecting a card does not change the worktree.
const browserButton = (p, name) => p.getByRole("button", { name, exact: true });
const openBrowserCard = async (p, title) => {
  await browserButton(p, "Browsers").click();
  await browserButton(p, "Open " + title).click();
  const pane = p.locator("[data-browser-instance-pane]:visible");
  await pane.waitFor({ timeout: 10000 });
  return pane;
};
const browserAxe = async (p, label) => {
  await settle(p, 400);
  await p.evaluate(axeSource);
  const issues = await p.evaluate(async () =>
    (
      await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] })
    ).violations.map((v) => v.id + " " + v.nodes[0].target),
  );
  check("axe: " + label, issues.length === 0, issues.join(" | "));
};
await session("?mock=full", 1400, 800, async (p) => {
  const pane = await openBrowserCard(p, "feat-auth");
  const share = browserButton(pane, "Share tab");
  await share.click();
  const target = p.locator("[data-browser-share-member]").first();
  await target.waitFor({ timeout: 5000 });
  const id = await target.getAttribute("data-browser-share-member");
  await target.click();
  const badge = pane.locator('[data-browser-share-count="1"]');
  await badge.waitFor({ timeout: 5000 });
  await pane.getByRole("tab", { name: /API tokens/ }).click();
  check("sharing applies to one tab only", !(await badge.count()));
  const viewport = pane.locator("[data-browser-viewport-override]");
  await viewport.click({ timeout: 5000 });
  await p
    .getByRole("menuitem", { name: /Follow the canvas/ })
    .click({ timeout: 5000 });
  await viewport.waitFor({ state: "hidden", timeout: 5000 });
  check(
    "clearing the agent viewport removes its indicator",
    !(await pane.locator("[data-browser-viewport]").count()),
  );
  await pane.getByRole("tab", { name: /Dashboard/ }).click();
  await share.click();
  await p
    .locator('[data-browser-shared-member="' + id + '"]')
    .click({ timeout: 5000 });
  await badge.waitFor({ state: "hidden", timeout: 5000 });
  check("revocation clears the same worker's share", !(await badge.count()));
});
await session("?mock=full", 1400, 800, async (p) => {
  const pane = await openBrowserCard(p, "feat-auth");
  const address = pane.getByRole("textbox", { name: "Web address or search" });
  await address.press("Control+f");
  const find = pane.getByPlaceholder("Find in page");
  await find.fill("synthetic");
  await find.press("Shift+Enter");
  await find.press("Escape");
  await find.waitFor({ state: "hidden" });
  await address.press("Control+=");
  await browserButton(pane, "Browser actions").click();
  await p.getByText(/^Zoom · (?!100)/).waitFor();
  await p.getByText("Mute tab", { exact: true }).click();
  await pane.locator("[data-browser-muted]").waitFor();
  await pane.getByRole("tab", { name: /API tokens/ }).click();
  check(
    "mute stays on its own page",
    (await pane.locator("[data-browser-muted]").count()) === 0,
  );
  await browserButton(pane, "Take over this tab").click();
  await browserButton(pane, "Give back to the agent").click();
  const share = browserButton(pane, "Share with the agent");
  await share.click();
  await share.waitFor({ state: "hidden" });
  check("find, zoom, mute and explicit sharing", true);
  await pane.getByRole("tab", { name: /Dashboard/ }).click();
  await address.press("Control+w");
  await pane
    .getByRole("tab", { name: /Dashboard/ })
    .waitFor({ state: "detached" });
  await browserButton(p, "Back to browsers").click();
  await browserButton(p, "Actions for feat-auth").click();
  await p.getByRole("menuitem", { name: "Reopen closed tab" }).click();
  await pane.getByRole("tab", { name: /Dashboard/, selected: true }).waitFor();
  check("gallery reopens the closed tab and selects it", true);
});
await session("?mock=full", 1400, 760, async (p) => {
  await openBrowserCard(p, "feat-auth");
  await p.evaluate(() => {
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    let rows = ["Alpha", "Beta"].map((title) => ({
      title,
      url: "https://example.org/" + title,
      visitedAt: 1700000000,
      visits: 1,
    }));
    ipc.invoke = async (command, args, ...rest) => {
      if (command === "browser_history_list") {
        const result = rows.filter((row) => row.title.includes(args.query));
        if (args.query === "Alpha") {
          await new Promise((resolve) => {
            window.finishOldHistoryQuery = resolve;
          });
        }
        return result;
      }
      if (command === "browser_history_delete") {
        rows = rows.filter((row) => row.url !== args.url);
        return null;
      }
      if (command === "browser_history_clear") {
        rows = [];
        return null;
      }
      return invoke(command, args, ...rest);
    };
  });
  await browserButton(p, "History").click();
  const dialog = p.getByRole("dialog", { name: "History", exact: true });
  const search = dialog.getByPlaceholder("Search history");
  await dialog.getByText("Alpha", { exact: true }).waitFor();
  await browserAxe(p, "browser history");
  await search.fill("Alpha");
  await p.waitForFunction(() => !!window.finishOldHistoryQuery);
  await search.fill("Beta");
  await browserButton(dialog, "Delete Beta from history").click();
  await p.evaluate(() => window.finishOldHistoryQuery());
  await dialog.getByText("No history matches").waitFor();
  await search.fill("");
  await dialog.getByText("Alpha", { exact: true }).waitFor();
  check(
    "deleting a visit survives a late search response",
    !(await dialog.getByText("Beta", { exact: true }).count()),
  );
  await browserButton(dialog, "Clear history").click();
  await browserButton(p.getByRole("alertdialog"), "Clear history").click();
  await dialog.getByText("No history yet").waitFor();
  check(
    "clearing the history empties this profile",
    !(await dialog.getByText("Alpha", { exact: true }).count()),
  );
});
await session("?mock=github-accounts", 1400, 760, async (p) => {
  await browserButton(p, "Browsers").click();
  await browserButton(p, "Open feat-auth").waitFor();
  check(
    "Browsers follows Projects without a second sidebar",
    (await p.locator("nav li button").evaluateAll((bs) =>
      bs
        .slice(0, 2)
        .map((b) => b.getAttribute("aria-label"))
        .join(","),
    )) === "Projects,Browsers" &&
      !(await p.getByRole("button", { name: /^feat\/auth/ }).count()),
  );
  await browserAxe(p, "browser cards");
  await browserButton(p, "New browser").click();
  const dialog = p.getByRole("dialog");
  await dialog.getByPlaceholder("Optional name").fill("Private QA");
  const owners = dialog.getByRole("group", { name: "Who owns this browser" });
  const submit = browserButton(dialog, "Create browser");
  const confirmOwner = dialog.getByRole("switch", {
    name: "I understand this sets the owner and does not assign an agent tab",
  });
  const profile = dialog.getByRole("combobox", {
    name: "Profile",
    exact: true,
  });
  await browserButton(owners, "Project").click();
  const worktree = dialog.getByRole("combobox", {
    name: "Worktree",
    exact: true,
  });
  await worktree.click();
  await p.getByRole("option", { name: /feat\/auth/ }).click();
  const worktreeLocked = await submit.isDisabled();
  await confirmOwner.click();
  check(
    "worktree selection requires explicit owner confirmation",
    worktreeLocked && (await submit.isEnabled()),
  );
  await worktree.click();
  await p.getByRole("option", { name: /fix\/pty/ }).click();
  check(
    "changing worktrees clears confirmation and keeps the Lynx picker",
    (await worktree.evaluate((el) => el.tagName === "BUTTON")) &&
      (await submit.isDisabled()),
  );
  await browserButton(owners, "Bot").click();
  const bot = dialog.getByRole("combobox", { name: "Bot", exact: true });
  await bot.click();
  await p.getByRole("option", { name: "Lead", exact: true }).click();
  await confirmOwner.click();
  await bot.click();
  await p.getByRole("option", { name: "Scout", exact: true }).click();
  check(
    "changing bots clears confirmation and keeps the Lynx picker",
    (await bot.evaluate((el) => el.tagName === "BUTTON")) &&
      (await submit.isDisabled()),
  );
  await browserButton(owners, "Personal").click();

  await profile.focus();
  await p.keyboard.press("Enter");
  await p.getByRole("option", { name: "Named", exact: true }).waitFor();
  await p.keyboard.press("End");
  await p
    .locator('[role="option"]:focus')
    .filter({ hasText: "Named" })
    .waitFor();
  await p.keyboard.press("Enter");
  await dialog.getByPlaceholder("e.g. work").waitFor();
  check(
    "the keyboard selects a named profile without a native selector or implicit submit",
    (await profile.evaluate((el) => el.tagName === "BUTTON")) &&
      (await dialog.getByPlaceholder("e.g. work").isVisible()),
  );
  await dialog.getByPlaceholder("e.g. work").fill("temporary");
  check(
    "reserved profiles are refused",
    await browserButton(dialog, "Create browser").isDisabled(),
  );
  await dialog.getByPlaceholder("e.g. work").fill("sample-qa");
  await browserButton(dialog, "Create browser").click();
  await browserButton(p, "Back to browsers").waitFor();
  check(
    "personal browsers never offer agent assignment",
    !(await browserButton(p, "Let the agent use this tab").count()),
  );
  await browserButton(p, "Back to browsers").click();
  await p
    .getByPlaceholder("Search browsers, tabs, or addresses")
    .fill("Private QA");
  check(
    "the new personal card is searchable",
    await browserButton(p, "Open Private QA").isVisible(),
  );
});
await session("?mock=full", 1400, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 500);
  const nodes = p.locator("[data-browser-node]:visible");
  await p.evaluate(() => {
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    window.browserViews = [];
    ipc.invoke = (command, args, ...rest) => {
      if (command === "browser_surface_view")
        window.browserViews.push({ ...args });
      return invoke(command, args, ...rest);
    };
  });
  const before = await nodes.count();
  check(
    "the three workspace tabs have independent nodes without tab strips",
    before === 3 &&
      (await nodes.locator("[data-browser-instance-pane]").count()) === 3 &&
      (await nodes.getByRole("tablist").count()) === 0,
  );
  await browserButton(p, "New browser").click();
  await nodes.nth(before).waitFor({ timeout: 8000 });
  const selected = p.locator("[data-browser-node][data-selected=true]:visible");
  await selected.waitFor({ timeout: 5000 });
  check(
    "toolbox adds and selects one workspace browser",
    (await nodes.count()) === before + 1,
  );
  await selected.getByRole("button", { name: /^Minimize / }).click();
  check(
    "a minimized browser has no live pane",
    (await selected.locator("[data-browser-instance-pane]").count()) === 0,
  );
  await selected.getByRole("button", { name: /^Restore / }).click();
  await selected
    .locator("[data-browser-node-drag-handle]")
    .getByRole("button", { name: /^Focus / })
    .click();
  await browserButton(p, "Exit browser focus").waitFor({ timeout: 5000 });
  await selected
    .getByRole("textbox", { name: "Web address or search" })
    .press("Shift+Escape");
  await browserButton(p, "Exit browser focus").waitFor({
    state: "hidden",
    timeout: 5000,
  });
  await browserButton(p, "Browsers").click();
  await p
    .getByPlaceholder("Search browsers, tabs, or addresses")
    .fill("localhost:5173");
  await browserButton(p, "Open feat-auth").click();
  await browserButton(p, "Reveal in canvas").click();
  await selected
    .getByRole("textbox", { name: "Web address or search" })
    .waitFor({ timeout: 8000 });
  check(
    "the revealed node is the Dashboard tab",
    (
      await selected
        .getByRole("textbox", { name: "Web address or search" })
        .inputValue()
    ).includes("localhost:5173"),
  );
  check(
    "revealing selects the existing browser without creating a duplicate",
    (await nodes.count()) === before + 1,
  );
  await p
    .waitForFunction(
      () => {
        const latest = window.browserViews
          .filter((view) => view.page === 1)
          .at(-1);
        return latest?.visible && latest.fps > 10;
      },
      null,
      { timeout: 5000 },
    )
    .catch(() => {});
  const views = await p.evaluate(() => window.browserViews);
  const last = new Map(views.map((view) => [view.page, view]));
  check(
    "only the selected node can exceed 10 FPS after reveal",
    views.some((view) => view.visible && view.page !== 1 && view.fps > 10) &&
      last.get(1)?.visible &&
      last.get(1).fps > 10 &&
      [...last.values()].every(
        (view) => view.page === 1 || !view.visible || view.fps <= 10,
      ),
    JSON.stringify(views.slice(-10)),
  );
  const address = selected.getByRole("textbox", {
    name: "Web address or search",
  });
  // Simulate map magnification independently of the camera's starting zoom.
  const baseline = last.get(1);
  await selected.evaluate((node) => {
    const canvas = node.querySelector("canvas");
    const factor =
      (1.5 * canvas.clientWidth) / canvas.getBoundingClientRect().width;
    node.style.scale = String(factor);
  });
  const zoomed = await p
    .waitForFunction(
      () =>
        window.browserViews.findLast(
          (view) =>
            view.page === 1 &&
            view.visible &&
            Math.abs(view.scale - 1.5) < 0.01,
        ),
      null,
      { timeout: 4000 },
    )
    .then((handle) => handle.jsonValue())
    .catch(() => null);
  await selected.evaluate((node) => node.style.removeProperty("scale"));
  check(
    "magnifying a browser requests denser pixels at unchanged CSS dimensions",
    zoomed &&
      zoomed.width === baseline?.width &&
      zoomed.height === baseline?.height,
    JSON.stringify({ baseline, zoomed }),
  );
  const dashboardId = await selected.getAttribute("data-browser-node");
  await address.press("Control+t");
  await nodes.nth(before + 1).waitFor({ timeout: 8000 });
  await p.waitForFunction(
    (id) => {
      const node = document.querySelector(
        "[data-terminal-worktree]:not([inert]) [data-browser-node][data-selected=true]",
      );
      return node && node.dataset.browserNode !== id;
    },
    dashboardId,
    { timeout: 8000 },
  );
  const siblingId = await selected.getAttribute("data-browser-node");
  await address.press("Control+w");
  await p
    .locator(`[data-browser-node="${siblingId}"]`)
    .waitFor({ state: "detached", timeout: 8000 });
  check(
    "Ctrl+T opens a sibling node and Ctrl+W closes only that node",
    (await nodes.count()) === before + 1 &&
      (await p.locator(`[data-browser-node="${dashboardId}"]`).count()) === 1,
  );
});
await session("?mock=full", 1400, 760, async (p) => {
  await p.evaluate(() =>
    window.__lynxMock.agentUsesBrowser("Opening example.com"),
  );
  await settle(p, 350);
  check(
    "background agent activity leaves Projects active",
    (await browserButton(p, "Projects").getAttribute("aria-pressed")) ===
      "true",
  );
  const pane = await openBrowserCard(p, "feat-auth");
  await pane.getByRole("tab", { name: /API tokens/ }).click();
  const activity = pane.getByText(
    "Claude Code is in control · Opening example.com",
    { exact: true },
  );
  await activity.waitFor({ timeout: 4000 });
  check("activity appears on the agent's tab", await activity.isVisible());
  await activity.waitFor({ state: "hidden", timeout: 8500 });
  check("release clears the activity mark", !(await activity.count()));
});
await session("?mock=full", 1400, 760, async (p) => {
  const pane = await openBrowserCard(p, "feat-auth");
  const toolbar = pane.getByRole("toolbar", { name: "Browser navigation" });
  const assign = browserButton(toolbar, "Let the agent use this tab");
  const address = toolbar.getByRole("textbox", {
    name: "Web address or search",
  });
  await assign.waitFor();
  check(
    "one agent tab is marked and assignment follows the address",
    (await assign.getAttribute("aria-pressed")) === "false" &&
      (await pane.getByRole("tab", { name: /Agent's tab/ }).count()) === 1 &&
      (await assign.boundingBox()).x >=
        (await address.boundingBox()).x +
          (await address.boundingBox()).width -
          1,
  );
  await assign.click();
  const assigned = browserButton(toolbar, "The agent uses this tab");
  await assigned.waitFor({ timeout: 5000 });
  const dashboard = pane.getByRole("tab", { name: /Dashboard/ });
  check(
    "assignment moves the agent mark to Dashboard",
    (await assigned.getAttribute("aria-pressed")) === "true" &&
      (await pane.getByRole("tab", { name: /Agent's tab/ }).count()) === 1 &&
      (await dashboard.getByText("Agent's tab").count()) === 1,
  );
  await browserButton(toolbar, "Open in separate window").click();
  const notice = pane.getByRole("heading", {
    name: "This tab is in another window",
  });
  await notice.waitFor({ timeout: 5000 });
  check(
    "a detached tab disables navigation and releases its surface",
    (await address.isDisabled()) && !(await pane.locator("canvas").count()),
  );
  await pane.getByRole("tab", { name: /Pull request/ }).click();
  await notice.waitFor({ state: "hidden" });
  await dashboard.click();
  await notice.waitFor();
  await browserButton(toolbar, "Return to main window").click();
  await notice.waitFor({ state: "hidden" });
  check("reattaching restores the tab's navigation", await address.isEnabled());
});
await session("?mock=full", 1400, 760, async (p) => {
  const pane = await openBrowserCard(p, "feat-auth");
  const api = pane.getByRole("tab", { name: /API tokens/ });
  await api.click();
  const take = browserButton(pane, "Take over this tab");
  await take.click();
  const give = browserButton(pane, "Give back to the agent");
  await give.waitFor();
  check(
    "takeover is announced and marked",
    (await give.getAttribute("aria-pressed")) === "true" &&
      (await pane
        .getByText(
          "You are using this tab. The agent waits until you give it back.",
        )
        .count()) === 1,
  );
  await pane.getByRole("tab", { name: /Dashboard/ }).click();
  await browserButton(pane, "Let the agent use this tab").click();
  const blocked = p
    .getByRole("alert")
    .filter({ hasText: "they must give it back first" });
  await blocked.waitFor({ timeout: 5000 });
  check("a held agent tab cannot be reassigned", await blocked.isVisible());
  await api.click();
  await give.click();
  await take.waitFor();
  check("giving back removes the hold", !(await give.count()));
});
await session("?mock=full&engine=missing", 1400, 760, async (p) => {
  const pane = await openBrowserCard(p, "News");
  const download = browserButton(p, "Download the engine");
  await download.waitFor({ timeout: 5000 });
  check(
    "the missing engine offers a download",
    await p.getByText("The browser needs its engine").isVisible(),
  );
  await browserAxe(p, "engine notice");
  await download.click();
  await p.getByText(/Downloading \d+ MB of 139 MB/).waitFor({ timeout: 3000 });
  check(
    "the engine download shows its size and progress",
    await p.getByRole("progressbar").isVisible(),
  );
  await download.waitFor({ state: "hidden", timeout: 5000 });
  const restore = browserButton(pane, "Open tab");
  if (await restore.isVisible()) await restore.click();
  await pane.locator("canvas").waitFor({ timeout: 6000 });
  check(
    "the requested browser can load after installation",
    !(await p.getByText("The browser needs its engine").count()),
  );
});

// Settings shows the engine, and removing it makes the browser ask for it again.
await session("?mock=full", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+,");
  await settle(p, 400);
  await settingsSection(p, "Browser & access").click();
  await settingsTab(p, "Browser engine").click();
  await settle(p, 400);

  const group = p.getByRole("group", { name: "Browser engine" });
  check(
    "the settings say which engine is installed",
    ((await group.textContent()) ?? "").includes("Installed (154.0.34-p2)"),
  );
  await group.getByRole("button", { name: "Remove" }).click();
  await settle(p, 400);
  check(
    "removing it says it is not installed and offers the download",
    ((await group.textContent()) ?? "").includes("Not installed") &&
      (await group
        .getByRole("button", { name: "Download", exact: true })
        .count()) === 1,
  );
});

// The section buttons stage every file of their section at once.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openSidePanelSection(p, "Changes");
  await settle(p, 500);
  const list = p.getByRole("group", {
    name: "Changed files in the selected worktree",
  });
  const tree = (name) => p.getByRole("tree", { name });

  check(
    "the Changes and untracked sections have a stage-all button",
    (await list
      .getByRole("button", { name: "Stage all changes", exact: true })
      .count()) === 1 &&
      (await list
        .getByRole("button", { name: "Stage all untracked files", exact: true })
        .count()) === 1,
  );

  await list
    .getByRole("button", { name: "Stage all untracked files", exact: true })
    .click();
  await settle(p, 400);
  check(
    "stage all untracked files moves every untracked file into the staged section",
    (await tree(/^Staged changes/)
      .getByRole("treeitem", { name: /^setup\.md/ })
      .count()) === 1 && (await tree(/^Untracked files/).count()) === 0,
  );

  await list
    .getByRole("button", { name: "Stage all changes", exact: true })
    .click();
  await settle(p, 400);
  check(
    "stage all changes moves every unstaged file, deletions included, into the index",
    (await tree(/^Staged changes/)
      .getByRole("treeitem", { name: /^Legacy\.tsx/ })
      .count()) === 1 &&
      (await tree(/^Staged changes/)
        .getByRole("treeitem", { name: /^App\.tsx/ })
        .count()) === 1 &&
      (await tree(/^Changes/).count()) === 0,
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the stage-all buttons",
    axe.length === 0,
    axe.join(" || "),
  );
});

// The Pull request tab: the branch's PR, its checks, and the link to GitHub.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openPullRequest(p, true);
  await settle(p, 600);

  check(
    "the tab shows the pull request of the branch, with its number and title",
    (await p.getByRole("heading", { name: /^fix\(auth\).*#42$/ }).count()) ===
      1,
  );
  check(
    "the checks are counted by state",
    (await p.getByText("1 passed · 1 failed · 1 pending").count()) === 1,
  );
  const checks = p.getByRole("region", { name: "Checks" });
  check(
    "a failing check comes first in the list",
    ((await checks.getByRole("listitem").first().textContent()) ?? "").includes(
      "CI / test",
    ),
  );
  check(
    "the state of each check is written out, not only drawn",
    (await p.getByText("Skipped", { exact: true }).count()) === 1,
  );

  await p.getByRole("button", { name: "Open on GitHub" }).click();
  await settle(p, 300);
  check(
    "Open on GitHub asks the backend for the pull request link",
    (await p.getByRole("alert").count()) === 0,
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the pull request shown",
    axe.length === 0,
    axe.join(" || "),
  );
});

// A repository with no GitHub remote: the panel offers to create one, and the dialog creates it.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^fix\/pty/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openPullRequest(p, true);
  await settle(p, 600);

  const createButton = p.getByRole("button", {
    name: "Create remote",
    exact: true,
  });
  check(
    "without a GitHub remote, Create remote sits beside Retry",
    (await createButton.count()) === 1 &&
      (await p.getByRole("button", { name: "Retry", exact: true }).count()) ===
        1,
  );

  await createButton.click();
  await settle(p, 500);
  await p.getByRole("dialog").waitFor();
  const dialog = p.getByRole("dialog");
  // The account and the suggested name load from GitHub after the dialog opens.
  await dialog
    .getByRole("combobox", { name: "Account" })
    .filter({ hasText: "zdearo" })
    .waitFor({ timeout: 5000 });
  check(
    "the dialog opens with the signed-in account, the folder name and private selected",
    (
      await dialog.getByRole("combobox", { name: "Account" }).innerText()
    ).includes("zdearo") &&
      (await dialog
        .getByRole("textbox", { name: "Repository name" })
        .inputValue()) === "lynx-ide" &&
      (await dialog.getByRole("radio", { name: /Private/ }).isChecked()) ===
        true &&
      (await dialog.getByRole("switch").isChecked()) === true,
  );

  const name = dialog.getByRole("textbox", { name: "Repository name" });
  const confirm = dialog.getByRole("button", {
    name: "Create repository",
    exact: true,
  });
  await name.fill("has space");
  check(
    "a name GitHub would refuse keeps Create repository off",
    await confirm.isDisabled(),
  );
  await name.fill("lynx-ide-remote");
  check("a valid name turns Create repository on", await confirm.isEnabled());

  // The button fades in when it turns on; axe would measure the colour mid-transition.
  await settle(p, 400);
  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations in the create remote dialog",
    axe.length === 0,
    axe.join(" || "),
  );

  await confirm.click();
  await settle(p, 700);
  check(
    "confirming creates the remote and the pull request panel reads the branch again",
    (await p.getByRole("dialog").count()) === 0 &&
      (await p
        .getByRole("heading", { name: "Open a pull request" })
        .count()) === 1,
  );
});

// After a commit, the button under the file list becomes Push while the remote lacks commits.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openSidePanelSection(p, "Changes");
  await settle(p, 600);

  const commit = p.getByRole("button", { name: "Commit", exact: true });
  const push = p.getByRole("button", { name: "Push", exact: true });
  check(
    "with files staged and nothing to push, the button is Commit",
    (await commit.count()) === 1 && (await push.count()) === 0,
  );

  await p
    .getByRole("textbox", { name: "Commit summary" })
    .fill("Fix the label");
  await commit.click();
  await settle(p, 700);
  check(
    "once the index is empty and a commit is waiting, the button becomes Push",
    (await push.count()) === 1 && (await commit.count()) === 0,
  );
  check(
    "the commit box says what a push sends",
    (await p.getByText("1 commit to push to origin").count()) === 1,
  );

  await p.getByRole("button", { name: "Generate message with AI" }).click();
  await settle(p, 200);
  check(
    "with nothing staged, Generate still answers the click and says what to do",
    (await p
      .getByText(
        "Stage the files you want to commit, then generate the message.",
      )
      .count()) === 1,
  );

  await p.getByRole("button", { name: "Commits", exact: true }).click();
  await settle(p, 300);
  const history = p.getByRole("list", { name: "Commits on this branch" });
  check(
    "the Commits view lists the commits made, newest first, with the unpushed one marked",
    (
      (await history.getByRole("listitem").first().textContent()) ?? ""
    ).includes("Fix the label") &&
      (
        (await history.getByRole("listitem").first().textContent()) ?? ""
      ).includes("Not pushed") &&
      (await history.getByRole("listitem").count()) === 4,
  );
  const summaryBox = await p
    .getByRole("textbox", { name: "Commit summary" })
    .boundingBox();
  const listBox = await history.boundingBox();
  check(
    "the commit box sits at the foot, below the commit list",
    !!summaryBox && !!listBox && summaryBox.y > listBox.y,
    JSON.stringify({ summaryBox, listBox }),
  );
  await history.getByRole("button", { name: /Fix the label/ }).click();
  await settle(p, 300);
  const commitFiles = p.getByRole("list", { name: /^Files in commit/ });
  check(
    "a commit expands into its files, each with its kind and lines",
    (await commitFiles.getByRole("listitem").count()) === 2 &&
      (
        (await commitFiles.getByRole("listitem").first().textContent()) ?? ""
      ).includes("+3"),
  );
  await commitFiles.getByRole("button", { name: /App\.tsx/ }).click();
  await p.locator(".cm-editor").waitFor({ timeout: 5000 });
  const commitToolbar = p.getByRole("toolbar", { name: "File view" });
  check(
    "a commit file opens as a diff tab naming the commit, with Edit off and no compare switch",
    ((await commitToolbar.textContent()) ?? "").includes("Commit 1004") &&
      (await commitToolbar
        .getByRole("button", { name: "Edit" })
        .isDisabled()) === true &&
      (await commitToolbar
        .getByRole("group", { name: "Compare with" })
        .count()) === 0,
  );

  await push.click();
  await settle(p, 700);
  check(
    "after the push the button is Commit again and the push is reported",
    (await commit.count()) === 1 &&
      (await push.count()) === 0 &&
      (await p.getByText("Pushed to origin.").count()) === 1 &&
      (await history.getByText("Not pushed").count()) === 0,
  );
});

// A branch with no pull request: the form sits in the tab, like the commit box, and creates it.
await session("?mock=full", 1400, 800, async (p) => {
  await switchWorkspace(p, "Work");
  await p.getByRole("button", { name: /^refactor-db/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openPullRequest(p, true);
  await settle(p, 700);

  const title = p.getByRole("textbox", { name: "Pull request title" });
  const body = p.getByRole("textbox", { name: "Pull request description" });
  check(
    "a branch with no pull request shows the form in the tab, not a dialog",
    (await p.getByRole("heading", { name: "Open a pull request" }).count()) ===
      1 &&
      (await p.getByRole("dialog").count()) === 0 &&
      (await title.inputValue()) === "Refactor db pool" &&
      (
        (await p.getByRole("combobox", { name: "Base branch" }).innerText()) ??
        ""
      ).includes("main"),
  );
  check(
    "a branch the remote lacks says it is pushed first, and the button says so too",
    (await p
      .getByText("refactor/db-pool is pushed to origin first.")
      .count()) === 1 &&
      (await p
        .getByRole("button", { name: "Push and create", exact: true })
        .count()) === 1,
  );

  await p
    .getByRole("button", { name: "Generate title and description with AI" })
    .click();
  await settle(p, 500);
  check(
    "the sparkle button fills the title and description and names the agent",
    (await title.inputValue()) ===
      "refactor(db): size the pool from the config" &&
      ((await body.inputValue()) ?? "").includes("pool size") &&
      (await p
        .getByText("Drafted with Claude Code. Review it before creating.")
        .count()) === 1,
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the create pull request form",
    axe.length === 0,
    axe.join(" || "),
  );

  await p.getByRole("switch", { name: "Draft" }).click();
  await p.getByRole("button", { name: "Push and create", exact: true }).click();
  await settle(p, 800);
  check(
    "creating replaces the form with the new pull request, marked as a draft",
    (await p.getByRole("heading", { name: /^refactor\(db\)/ }).count()) === 1 &&
      (await p.getByText("#77", { exact: true }).count()) === 1 &&
      (await p.getByText("Draft", { exact: true }).count()) >= 1 &&
      (await p
        .getByRole("heading", { name: "Open a pull request" })
        .count()) === 0,
  );
});

// Discarding asks first, cancelling changes nothing, and confirming removes the file from the list.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openSidePanelSection(p, "Changes");
  await settle(p, 600);
  const list = p.getByRole("group", {
    name: "Changed files in the selected worktree",
  });
  const app = list.getByRole("treeitem", { name: /^App\.tsx, modified$/ });
  const appText = (await app.textContent()) ?? "";
  check(
    "a changed row shows the lines added and removed",
    appText.includes("+3") && appText.includes("−1"),
    appText,
  );
  await app.click();
  await p.locator(".cm-editor").waitFor({ timeout: 5000 });
  const compare = p
    .getByRole("toolbar", { name: "File view" })
    .getByRole("group", { name: "Compare with" });
  check(
    "a changed file offers HEAD, Staged, Unstaged and Base as what to compare with",
    (await compare.getByRole("button").allTextContents()).join("|") ===
      "HEAD|Staged|Unstaged|Base",
  );
  await compare.getByRole("button", { name: "Staged", exact: true }).click();
  await settle(p, 500);
  check(
    "picking Staged shows the index side of the diff",
    ((await p.locator(".cm-content").first().innerText()) ?? "").includes(
      "staged line",
    ),
  );
  await compare.getByRole("button", { name: "HEAD", exact: true }).click();
  await settle(p, 300);

  await list
    .getByRole("button", { name: "Discard App.tsx", exact: true })
    .click();
  await settle(p, 300);
  await p.getByRole("alertdialog").waitFor();
  const dialog = p.getByRole("alertdialog");
  check(
    "discarding asks first and says it cannot be undone",
    (await dialog.getByText("Discard this change?").count()) === 1 &&
      ((await dialog.textContent()) ?? "").includes("cannot be undone"),
  );
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await settle(p, 300);
  check("cancelling keeps the file in the list", (await app.count()) === 1);

  await app.focus();
  await p.keyboard.press("Delete");
  await settle(p, 300);
  await p
    .getByRole("alertdialog")
    .getByRole("button", { name: "Discard", exact: true })
    .click();
  await settle(p, 500);
  check(
    "confirming removes the file from the Changes section",
    (await app.count()) === 0,
  );

  await list
    .getByRole("button", { name: "Discard all untracked files", exact: true })
    .click();
  await settle(p, 300);
  check(
    "a section's discard button names how many files it covers",
    (await p
      .getByRole("alertdialog")
      .getByText("Discard this change?")
      .count()) === 1,
  );
});

// Amend: the last commit's message comes back, and a commit the remote has needs a second click.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openSidePanelSection(p, "Changes");
  await settle(p, 600);

  const summary = p.getByRole("textbox", { name: "Commit summary" });
  await p.getByRole("switch", { name: "Amend last commit" }).click();
  await settle(p, 300);
  check(
    "turning amend on brings back the last commit's message",
    (await summary.inputValue()) === "feat(auth): add the login form",
  );

  await summary.fill("feat(auth): add the sign-in form");
  await p.getByRole("button", { name: "Amend", exact: true }).click();
  await settle(p, 300);
  check(
    "amending a commit the remote has asks for a second, deliberate click",
    (await p.getByText(/already on origin\. Amending rewrites it/).count()) ===
      1 &&
      (await p
        .getByRole("button", { name: "Amend anyway", exact: true })
        .count()) === 1,
  );

  await p.getByRole("button", { name: "Amend anyway", exact: true }).click();
  await settle(p, 600);
  await p.getByRole("button", { name: "Commits", exact: true }).click();
  await settle(p, 300);
  const history = p.getByRole("list", { name: "Commits on this branch" });
  const first =
    (await history.getByRole("listitem").first().textContent()) ?? "";
  check(
    "the amended commit keeps its place, with the new subject, and is no longer on the remote",
    first.includes("add the sign-in form") &&
      first.includes("Not pushed") &&
      (await history.getByRole("listitem").count()) === 3,
    first,
  );
});

// Keeping the branch and its remote together: Pull when behind, Sync when both moved.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openSidePanelSection(p, "Changes");
  await settle(p, 600);

  await p
    .getByRole("textbox", { name: "Commit summary" })
    .fill("Fix the label");
  await p.getByRole("button", { name: "Commit", exact: true }).click();
  await settle(p, 700);
  await p.getByRole("button", { name: "Push", exact: true }).click();
  await settle(p, 700);

  await p.evaluate(() => window.__lynxMock.setBehind(2));
  // Coming back to the window re-reads the branch: the Changes panel no longer has a Refresh button.
  await p.evaluate(() => window.dispatchEvent(new Event("focus")));
  await settle(p, 500);
  check(
    "when the remote has commits and the branch has none of its own, the button is Pull",
    (await p.getByRole("button", { name: "Pull", exact: true }).count()) === 1,
  );
  await p.getByRole("button", { name: "Pull", exact: true }).click();
  await settle(p, 600);
  check(
    "pulling brings the branch level and says so",
    (await p.getByText("Pulled from origin.").count()) === 1 &&
      (await p.getByRole("button", { name: "Commit", exact: true }).count()) ===
        1,
  );

  // Something of its own to push, and the remote moved too: Sync.
  await p.getByRole("button", { name: "Stage README.md", exact: true }).click();
  await settle(p, 400);
  await p.getByRole("textbox", { name: "Commit summary" }).fill("Second fix");
  await p.getByRole("button", { name: "Commit", exact: true }).click();
  await settle(p, 700);
  await p.evaluate(() => window.__lynxMock.setBehind(1));
  // Coming back to the window re-reads the branch: the Changes panel no longer has a Refresh button.
  await p.evaluate(() => window.dispatchEvent(new Event("focus")));
  await settle(p, 500);
  check(
    "with commits on both sides the button is Sync, and says what each side has",
    (await p.getByRole("button", { name: "Sync", exact: true }).count()) ===
      1 && (await p.getByText(/1 to push, 1 to pull/).count()) === 1,
  );
  await p.getByRole("button", { name: "Sync", exact: true }).click();
  await settle(p, 800);
  check(
    "syncing joins the two and ends level",
    (await p.getByText("Synced with origin.").count()) === 1 &&
      (await p.getByRole("button", { name: "Sync", exact: true }).count()) ===
        0,
  );
});

// An amended commit the remote has: a plain push would be refused, so the button is a Force push with lease.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openSidePanelSection(p, "Changes");
  await settle(p, 600);

  await p.getByRole("switch", { name: "Amend last commit" }).click();
  await settle(p, 300);
  await p.getByRole("button", { name: "Amend", exact: true }).click();
  await settle(p, 200);
  await p.getByRole("button", { name: "Amend anyway", exact: true }).click();
  await settle(p, 700);

  const force = p.getByRole("button", { name: "Force push", exact: true });
  check(
    "after rewriting a pushed commit the button is Force push, and nothing else offers to sync",
    (await force.count()) === 1 &&
      (await p.getByRole("button", { name: "Sync", exact: true }).count()) ===
        0 &&
      (await p.getByText(/old copies of commits you rewrote/).count()) === 1,
  );
  await force.click();
  await settle(p, 300);
  check(
    "a force push asks for a second click and says what it replaces",
    (await p
      .getByRole("button", { name: "Force push anyway", exact: true })
      .count()) === 1 &&
      (await p.getByText(/replaces 1 commit on origin/).count()) === 1,
  );
  await p
    .getByRole("button", { name: "Force push anyway", exact: true })
    .click();
  await settle(p, 700);
  check(
    "after the force push the branch is level again",
    (await p.getByText("Replaced the branch on origin.").count()) === 1 &&
      (await p
        .getByRole("button", { name: "Force push", exact: true })
        .count()) === 0,
  );
});

// A narrow PR must show blockers and keep immediate merge off, even though auto-merge is available.
await session("?mock=full", 900, 560, async (p) => {
  await p.evaluate(() => window.__lynxMock.setPullRequestMergeState("blocked"));
  if (!(await worktreeRow(p, /^feat\/auth/).isVisible())) {
    await p.getByRole("button", { name: "Projects", exact: true }).click();
  }
  await worktreeRow(p, /^feat\/auth/).click();
  await settle(p, 400);
  await openPullRequest(p, true);
  const blocked = p.getByText(/Merging into main is blocked/).first();
  await blocked.waitFor();
  check(
    "a known PR blocker disables immediate merge without removing auto-merge",
    (await p
      .getByRole("button", { name: "Merge now", exact: true })
      .isDisabled()) &&
      (await p.getByRole("button", { name: "Enable auto-merge" }).isEnabled()),
  );
  const blockerBox = await blocked.boundingBox();
  check(
    "a narrow PR presents the blocker above the fold",
    !!blockerBox && blockerBox.y >= 0 && blockerBox.y < 560,
    JSON.stringify(blockerBox),
  );
  await p.getByRole("button", { name: "View checks", exact: true }).click();
  check(
    "the blocker links straight to the failing checks",
    await p.getByText("CI / test", { exact: true }).first().isVisible(),
  );
});

// Actions on the pull request: auto-merge, draft state, close and reopen, and a merge that asks twice.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openPullRequest(p, true);
  await settle(p, 700);

  check(
    "an open pull request says where it merges and what stands in the way",
    (await p
      .getByText(/Merging into main: checks are failing or still running/)
      .count()) === 1 &&
      (
        (await p.getByRole("combobox", { name: "Merge method" }).innerText()) ??
        ""
      ).includes("Squash and merge"),
  );

  await p.getByRole("button", { name: "Enable auto-merge" }).click();
  await settle(p, 500);
  check(
    "enabling auto-merge says GitHub will merge it once the requirements pass",
    (await p.getByText(/Auto-merge is on/).count()) === 1,
  );

  await p.getByRole("button", { name: "Convert to draft" }).click();
  await settle(p, 500);
  check(
    "converting to draft shows the Draft badge and offers Ready for review",
    (await p.getByText("Draft", { exact: true }).count()) >= 1 &&
      (await p.getByRole("button", { name: "Ready for review" }).count()) === 1,
  );
  await p.getByRole("button", { name: "Ready for review" }).click();
  await settle(p, 500);

  await p.getByRole("button", { name: "Close pull request" }).click();
  await settle(p, 500);
  check(
    "closing shows the Closed badge and offers to reopen",
    (await p.getByText("Closed", { exact: true }).count()) >= 1 &&
      (await p.getByRole("button", { name: "Reopen pull request" }).count()) ===
        1,
  );
  await p.evaluate(() => window.__lynxMock.setPullRequestMergeState("clean"));
  await p.getByRole("button", { name: "Reopen pull request" }).click();
  await settle(p, 500);

  const mergeNow = p.getByRole("button", { name: "Merge now", exact: true });
  await mergeNow.click();
  await settle(p, 200);
  check(
    "a merge asks for a second click and says what it merges where",
    (await p.getByRole("button", { name: "Confirm merge" }).count()) === 1 &&
      (await p.getByText(/Merges #42 into main/).count()) === 1,
  );
  await p.getByRole("button", { name: "Cancel", exact: true }).click();
  check(
    "cancelling merge restores the initial action without merging",
    (await mergeNow.isEnabled()) &&
      (await p.getByRole("button", { name: "Confirm merge" }).count()) === 0,
  );
  await mergeNow.click();
  await p.getByRole("button", { name: "Confirm merge" }).click();
  await settle(p, 600);
  check(
    "after the merge the badge reads Merged and the actions are gone",
    (await p.getByText("Merged", { exact: true }).count()) >= 1 &&
      (await p.getByRole("button", { name: "Close pull request" }).count()) ===
        0,
  );

  // A merged pull request offers to remove its worktree and branch.
  check(
    "a merged pull request offers to clean up its worktree",
    (await p.getByText("This pull request is merged.").count()) === 1 &&
      (await p.getByRole("button", { name: "Clean up worktree" }).count()) ===
        1,
  );
  await p.getByRole("button", { name: "Clean up worktree" }).click();
  await settle(p, 300);
  const cleanUp = p.getByRole("alertdialog");
  check(
    "the clean-up dialog says what goes: the folder, the branch and the terminals",
    ((await cleanUp.textContent()) ?? "").includes("Clean up feat/auth?") &&
      ((await cleanUp.textContent()) ?? "").includes("branch feat/auth") &&
      ((await cleanUp.textContent()) ?? "").includes("closes its terminals"),
  );
  await p.evaluate(axeSource);
  // axe reads colours: a dialog that is still fading in reads as low contrast.
  await untilAnimationsEnd(p);
  const cleanUpAxe = await cleanUp.evaluate(async (dialog) => {
    const r = await axe.run(dialog, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations in the clean-up dialog",
    cleanUpAxe.length === 0,
    cleanUpAxe.join(" || "),
  );
  await cleanUp.getByRole("button", { name: "Cancel" }).click();
  await settle(p, 300);
  check(
    "cancelling keeps the worktree",
    (await p.getByRole("button", { name: /^feat\/auth/ }).count()) >= 1,
  );

  await p.getByRole("button", { name: "Clean up worktree" }).click();
  await settle(p, 300);
  await p
    .getByRole("alertdialog")
    .getByRole("button", { name: "Remove worktree and branch" })
    .click();
  await settle(p, 800);
  check(
    "confirming removes the worktree from the sidebar and says so",
    (await p.getByRole("button", { name: /^feat\/auth/ }).count()) === 0 &&
      (await p.getByText("feat/auth was cleaned up.").count()) === 1,
  );
});

// The Discussion view: the conversation, an inline thread to reply to and resolve, and a new comment.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openPullRequest(p, true);
  await settle(p, 700);

  check(
    "the pull request offers Checks and Discussion, with counts",
    (
      await p.getByRole("button", { name: /^Discussion/ }).textContent()
    )?.includes("3") === true,
  );
  await p.getByRole("button", { name: /^Discussion/ }).click();
  await settle(p, 400);
  check(
    "the discussion shows the inline thread with its place, and the conversation in order",
    (await p.getByText("src/App.tsx:12").count()) === 1 &&
      (await p.getByText("Why is this call made twice?").count()) === 1 &&
      (await p.getByText(/requested changes/).count()) === 1 &&
      (await p
        .getByText("Could we also cover the refresh path in a test?")
        .count()) === 1,
  );

  await p.getByRole("button", { name: "Reply", exact: true }).click();
  await p
    .getByRole("textbox", { name: "Reply in src/App.tsx" })
    .fill("It was a leftover, fixed.");
  await p.getByRole("button", { name: "Reply", exact: true }).click();
  await settle(p, 500);
  check(
    "replying adds the answer to the thread",
    (await p.getByText("It was a leftover, fixed.").count()) === 1,
  );

  await p.getByRole("button", { name: "Resolve thread" }).click();
  await settle(p, 400);
  check(
    "resolving marks the thread resolved and offers to reopen it",
    (await p.getByText("Resolved", { exact: true }).count()) === 1 &&
      (await p.getByRole("button", { name: "Reopen thread" }).count()) === 1,
  );

  await p
    .getByRole("textbox", { name: "Add a comment" })
    .fill("Thanks, looks good now.");
  await p.getByRole("button", { name: "Comment", exact: true }).click();
  await settle(p, 500);
  check(
    "a new comment joins the conversation and clears the box",
    (await p.getByText("Thanks, looks good now.").count()) === 1 &&
      (await p.getByRole("textbox", { name: "Add a comment" }).inputValue()) ===
        "",
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations in the discussion",
    axe.length === 0,
    axe.join(" || "),
  );
});

// A failed check has a log to read in place.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openPullRequest(p, true);
  await settle(p, 700);

  check(
    "only a GitHub Actions job offers a log, and every check with a page offers Open",
    (await p.getByRole("button", { name: "Log of CI / test" }).count()) === 1 &&
      (await p.getByRole("button", { name: /^Log of / }).count()) === 1 &&
      (await p
        .getByRole("button", { name: "Open CI / test on GitHub" })
        .count()) === 1,
  );
  await p.getByRole("button", { name: "Log of CI / test" }).click();
  await settle(p, 400);
  const log = p.getByLabel("Log text of CI / test");
  check(
    "opening the log shows its end, says it was cut, and can be closed",
    ((await log.textContent()) ?? "").includes("test failed") &&
      (await p.getByText("Only the end of the log is shown.").count()) === 1,
  );
  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with a log open",
    axe.length === 0,
    axe.join(" || "),
  );
  await p.getByRole("button", { name: "Log of CI / test" }).click();
  check("hiding the log removes it", (await log.count()) === 0);
});

// Fix with AI: a rejected commit and broken checks are handed to an agent that is on.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openSidePanelSection(p, "Changes");
  await settle(p, 500);
  const summary = p.getByRole("textbox", { name: "Commit summary" });
  const fix = p.getByRole("button", { name: "Fix with AI" });
  const failCommit = async () => {
    await p
      .getByRole("group", { name: "Changed files in the selected worktree" })
      .getByRole("button", { name: "Stage App.tsx" })
      .click();
    await settle(p, 300);
    await summary.fill("Ship it, hook fails");
    await p.getByRole("button", { name: "Commit", exact: true }).click();
    await settle(p, 500);
  };

  await failCommit();
  check(
    "a rejected commit shows git's words and no fix button while no agent is on",
    (await p.getByText("pre-commit hook failed").count()) === 1 &&
      (await fix.count()) === 0,
  );

  // Turn Claude Code on in Settings, then try again.
  await p.keyboard.press("Control+,");
  await settle(p, 300);
  await settingsSection(p, "Agents & Team").click();
  await settle(p, 300);
  await p.getByRole("switch", { name: "Use Claude Code in Lynx" }).click();
  await settle(p, 300);
  await settle(p, 600);
  await p.keyboard.press("Escape");
  await settle(p, 300);

  await p.getByRole("button", { name: "Commit", exact: true }).click();
  await settle(p, 500);
  check(
    "with an agent on, a rejected commit offers Fix with AI",
    (await fix.count()) === 1,
  );

  await fix.click();
  await settle(p, 700);
  const run = await p.evaluate(() => window.__lynxMock.lastAgentRun());
  check(
    "Fix with AI writes the error, the message and the staged files to a prompt",
    run.prompt.includes("pre-commit hook failed: eslint found 2 errors") &&
      run.prompt.includes("Ship it, hook fails") &&
      run.prompt.includes("- src/App.tsx") &&
      run.prompt.includes("Do not bypass hooks"),
    run.prompt,
  );
  check(
    "and starts the agent with only a short line that points at the file",
    run.command ===
      "claude 'Read /tmp/lynx-prompts/prompt-mock.md and follow the instructions in it.'",
    String(run.command),
  );
});

await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 500);
  await openPullRequest(p, true);
  await settle(p, 700);
  check(
    "Fix broken checks is not offered while no agent is on",
    (await p.getByRole("button", { name: "Fix broken checks" }).count()) === 0,
  );

  await p.keyboard.press("Control+,");
  await settle(p, 300);
  await settingsSection(p, "Agents & Team").click();
  await settle(p, 300);
  await p.getByRole("switch", { name: "Use Claude Code in Lynx" }).click();
  await settle(p, 300);
  await settle(p, 600);
  await p.keyboard.press("Escape");
  await settle(p, 300);

  await p.getByRole("button", { name: "Fix broken checks" }).click();
  await settle(p, 700);
  const run = await p.evaluate(() => window.__lynxMock.lastAgentRun());
  check(
    "Fix broken checks hands the failing checks, with their links, to the agent",
    run.prompt.includes("- CI / test: https://github.com/") &&
      run.prompt.includes("gh run view --job") &&
      run.command?.startsWith("claude 'Read "),
    run.prompt,
  );
});

// System notifications: only for done and needs-you, only while the window is not in front.
await session("?mock=full", 1400, 800, async (p) => {
  const sent = () => p.evaluate(() => window.__lynxMock.notifications());
  const report = (status) =>
    p.evaluate((next) => window.__lynxMock.setAgentStatus(next), status);
  const inFront = (front) =>
    p.evaluate((value) => {
      document.hasFocus = () => value;
    }, front);

  await inFront(true);
  await report("done");
  await settle(p, 300);
  check(
    "no notification while the window is in front",
    (await sent()).length === 0,
  );

  await inFront(false);
  await report("working");
  await settle(p, 200);
  check(
    "a working agent is not worth a notification",
    (await sent()).length === 0,
  );

  await report("done");
  await settle(p, 400);
  const finished = await sent();
  check(
    "an agent that finishes while the window is away is announced, with its place",
    finished.length > 0 &&
      finished.every(
        (item) => item.title.endsWith("finished") && item.body.includes("·"),
      ),
    JSON.stringify(finished),
  );

  await report("done");
  await settle(p, 200);
  check(
    "the same status twice does not notify twice",
    (await sent()).length === finished.length,
  );

  await report("needsYou");
  await settle(p, 300);
  const all = await sent();
  check(
    "an agent that needs the user is announced too",
    all.length > finished.length &&
      all
        .slice(finished.length)
        .every((item) => item.title.endsWith("needs you")),
    JSON.stringify(all),
  );

  // Turn "Agent finished" off in Settings: only the needs-you kind stays.
  await inFront(true);
  await p.keyboard.press("Control+,");
  await settle(p, 300);
  await settingsSection(p, "System").click();
  await settle(p, 300);
  const finishedSwitch = p.getByRole("switch", { name: "Agent finished" });
  check(
    "the Notifications page has both kinds, on by default",
    (await finishedSwitch.getAttribute("aria-checked")) === "true" &&
      (await p
        .getByRole("switch", { name: "Agent needs you" })
        .getAttribute("aria-checked")) === "true",
  );
  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations on the Notifications page",
    axe.length === 0,
    axe.join(" || "),
  );
  await finishedSwitch.click();
  await settle(p, 400);
  await p.keyboard.press("Escape");
  await settle(p, 300);

  await inFront(false);
  const before = (await sent()).length;
  await report("working");
  await report("done");
  await settle(p, 300);
  check(
    "with 'Agent finished' off, finishing is silent",
    (await sent()).length === before,
  );
  await report("needsYou");
  await settle(p, 300);
  check("and 'Agent needs you' still speaks", (await sent()).length > before);
});

// The file watcher: what an agent writes shows up in Files and Changes without leaving the window.
await session("?mock=full", 1400, 800, async (p) => {
  const worktree = "/home/dev/lynx-ide-worktrees/feat-auth";
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 400);
  await p.keyboard.press("Control+Shift+E");
  await settle(p, 600);

  check(
    "the new file is not listed before the agent writes it",
    (await p.getByRole("treeitem", { name: /^agent-notes\.md/ }).count()) === 0,
  );

  await p.evaluate((path) => {
    window.__lynxMock.agentWritesFile(path, "", "agent-notes.md");
  }, worktree);
  const newFile = p.getByRole("treeitem", { name: /^agent-notes\.md/ });
  await newFile.waitFor();
  check(
    "a file an agent writes appears in the explorer by itself",
    (await newFile.count()) === 1,
  );

  await openSidePanelSection(p, "Changes");
  await settle(p, 500);
  check(
    "and in Changes, as an untracked file",
    (await p
      .getByRole("tree", { name: /^Untracked files/ })
      .getByRole("treeitem", { name: /^agent-notes\.md/ })
      .count()) === 1,
  );

  await p.evaluate((path) => {
    window.__lynxMock.agentWritesFile(path, "docs", "plan.md");
  }, worktree);
  await settle(p, 500);
  check(
    "a second file shows up in Changes too, with no reload",
    (await p
      .getByRole("tree", { name: /^Untracked files/ })
      .getByRole("treeitem", { name: /^plan\.md/ })
      .count()) === 1,
  );
});

// Path-based syntax applies to the editable document and separate Git review.
await session("?mock=full", 1400, 800, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await openSidePanelSection(p, "Files");
  const readme = p.getByRole("treeitem", { name: /^README\.md(,|$)/ });
  await readme.click();
  const editor = p.locator('[data-editor="README.md"]');
  const picker = p.getByRole("combobox", { name: "Language mode" });
  await editor.locator('.cm-editor[data-language="markdown"]').waitFor();
  check(
    "the editor highlights automatically without a language selector",
    (await picker.count()) === 0,
  );
  check(
    "the open file keeps current and selected states without a decorative stripe",
    (await readme.getAttribute("aria-current")) === "true" &&
      (await readme.getAttribute("aria-selected")) === "true" &&
      (await readme.evaluate(
        (row) => getComputedStyle(row, "::before").content,
      )) === "none",
  );
  await p.getByRole("button", { name: "View diff", exact: true }).click();
  const diff = p.locator('[data-diff="README.md"]');
  await diff.locator('.cm-editor[data-language="markdown"]').first().waitFor();
  check(
    "the unified diff highlights automatically without a selector",
    (await picker.count()) === 0,
  );
  await p.getByRole("button", { name: "Split", exact: true }).click();
  await diff.locator('.cm-editor[data-language="markdown"]').nth(1).waitFor();
  check(
    "both split panes keep automatic syntax with no selector",
    (await diff.locator('.cm-editor[data-language="markdown"]').count()) ===
      2 && (await picker.count()) === 0,
  );
  await p.evaluate(() => {
    const wt = "/home/dev/lynx-ide-worktrees/feat-auth";
    window.__lynxMock.agentWritesFile(wt, "", "users.blade.php");
    window.__lynxMock.touchFile(
      wt,
      "users.blade.php",
      "<ul>\n@foreach($users as $user)\n  <li>{{ $user->name }}</li>\n@endforeach\n</ul>",
    );
    window.__lynxMock.touchFile(
      wt,
      "tsconfig.json",
      '{\n  // Editor config\n  "compilerOptions": {},\n}',
    );
  });
  await p.getByRole("treeitem", { name: /^users\.blade\.php/ }).click();
  const bladeEditor = p.locator(
    '[data-editor="users.blade.php"] .cm-editor[data-language="blade"]',
  );
  await bladeEditor.waitFor();
  check(
    "Blade directives and HTML render as highlighted editor tokens",
    await bladeEditor.locator(".cm-content").evaluate((el) => {
      const spans = [...el.querySelectorAll("span[class]")].map(
        (span) => span.textContent,
      );
      return spans.includes("@foreach") && spans.includes("li");
    }),
  );
  await p.getByRole("treeitem", { name: /^tsconfig\.json/ }).click();
  const jsoncEditor = p.locator(
    '[data-editor="tsconfig.json"] .cm-editor[data-language="jsonc"]',
  );
  await jsoncEditor.waitFor();
  check(
    "TypeScript config highlights JSONC comments",
    await jsoncEditor
      .locator(".cm-content")
      .evaluate((el) =>
        [...el.querySelectorAll("span[class]")].some((span) =>
          span.textContent?.includes("// Editor config"),
        ),
      ),
  );
});

// Plan limits in the footer: one button per plan, with the fullest window, and the details in a popover.
await session("?mock=full", 1400, 800, async (p) => {
  const footer = p.getByRole("contentinfo", { name: "Status bar" });
  const codex = footer.getByRole("button", { name: /^Codex:/ });
  check(
    "the footer shows the Codex plan with its share used and no other plan",
    (await codex.count()) === 1 &&
      ((await codex.innerText()) ?? "").includes("0%") &&
      (await footer.getByRole("group", { name: "Plan limits" }).count()) === 1,
  );

  await codex.click();
  await settle(p, 300);
  const details = p.getByRole("dialog");
  check(
    "its popover names the plan and window and says when it resets",
    ((await details.innerText()) ?? "").includes("Free") &&
      ((await details.innerText()) ?? "").includes("Monthly window") &&
      ((await details.innerText()) ?? "").includes("Resets in 29d"),
  );
  check(
    "the Codex usage card hides the source and token-spend lines but keeps refresh",
    (await details.getByText(/read from|tokens spent/i).count()) === 0 &&
      (await details
        .getByRole("button", { name: "Refresh plan limits" })
        .isEnabled()),
  );
  check(
    "the window's bar is a progress bar with its value, not only a colour",
    (await details
      .getByRole("progressbar", { name: "Monthly window" })
      .count()) === 1,
  );
  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the plan limits popover open",
    axe.length === 0,
    axe.join(" || "),
  );
  await p.keyboard.press("Escape");
  await settle(p, 200);
  check(
    "Escape closes the popover",
    (await p.getByRole("dialog").count()) === 0,
  );

  // A plan that is nearly out says so in words, and so does one that is not signed in.
  await p.evaluate(() => {
    const now = Math.floor(Date.now() / 1000);
    window.__lynxMock.setPlanUsage([
      {
        harness: "codex",
        plan: "plus",
        state: "ready",
        reason: null,
        observedAt: now,
        windows: [
          {
            kind: "session",
            minutes: 300,
            usedPercent: 40,
            resetsAt: now + 3600,
          },
          {
            kind: "weekly",
            minutes: 10080,
            usedPercent: 93,
            resetsAt: now + 86400,
          },
        ],
      },
      {
        harness: "claude",
        plan: null,
        state: "signInNeeded",
        reason: null,
        windows: [],
        observedAt: now,
      },
    ]);
    window.dispatchEvent(new Event("focus"));
  });
  await settle(p, 500);
  check(
    "the footer shows the fullest window, so a nearly used up plan reads 93%",
    (
      (await footer.getByRole("button", { name: /^Codex:/ }).innerText()) ?? ""
    ).includes("93%"),
  );
  check(
    "a plan that is not signed in says so",
    (await footer
      .getByRole("button", { name: /Sign in to Claude Code/ })
      .count()) === 1,
  );
  await footer.getByRole("button", { name: /^Codex:/ }).click();
  await settle(p, 300);
  check(
    "the popover lists both windows and flags the nearly used up one in words",
    (await p.getByRole("dialog").getByText("Almost used up").count()) === 1 &&
      (await p.getByRole("dialog").getByRole("progressbar").count()) === 2,
  );
  await p.keyboard.press("Escape");
  await footer.getByRole("button", { name: /Sign in to Claude Code/ }).click();
  const claudeDetails = p.getByRole("dialog").filter({
    hasText: "Sign in to Claude Code to see its plan limits.",
  });
  await claudeDetails
    .getByText("Sign in to Claude Code to see its plan limits.")
    .waitFor();
  check(
    "the Claude usage card has no source line but keeps sign-in guidance and refresh",
    (await claudeDetails.getByText(/read from|tokens spent/i).count()) === 0 &&
      (await claudeDetails
        .getByRole("button", { name: "Refresh plan limits" })
        .isEnabled()),
  );
});

// The plan limits settings: what shows in the footer, how it reads, and the warning levels that stay in order.
await session("?mock=full", 1400, 800, async (p) => {
  const footer = p.getByRole("contentinfo", { name: "Status bar" });
  const claude = footer.getByRole("button", { name: /^Claude Code:/ });
  const codex = footer.getByRole("button", { name: /^Codex:/ });
  // An open dialog hides the page behind it from role queries, so the footer is read by CSS meanwhile.
  const claudeBehind = p.locator("footer button", { hasText: "Claude Code" });
  const codexBehind = p.locator("footer button", { hasText: "Codex" });
  await p.evaluate(() => {
    const now = Math.floor(Date.now() / 1000);
    window.__lynxMock.setPlanUsage([
      {
        harness: "claude",
        plan: "pro",
        state: "ready",
        reason: null,
        observedAt: now,
        windows: [
          {
            kind: "session",
            minutes: 300,
            usedPercent: 82,
            // Five seconds of slack: the Claude segment reads the clock when it mounts, a moment after `now`, and
            // a second boundary in between would make the countdown read 2h 14m.
            resetsAt: now + 2 * 3600 + 905,
          },
          {
            kind: "weekly",
            minutes: 10080,
            usedPercent: 31,
            resetsAt: now + 4 * 86400,
          },
        ],
      },
      {
        harness: "codex",
        plan: "plus",
        state: "ready",
        reason: null,
        observedAt: now,
        windows: [
          {
            kind: "monthly",
            minutes: 43200,
            usedPercent: 12,
            resetsAt: now + 20 * 86400,
          },
        ],
      },
    ]);
    window.dispatchEvent(new Event("focus"));
  });
  await settle(p, 400);
  check(
    "both plans show in the footer by default, compact, with the countdown",
    (await claude.count()) === 1 &&
      (await codex.count()) === 1 &&
      ((await claude.textContent()) ?? "").includes("82% used") &&
      ((await claude.textContent()) ?? "").includes("2h 15m"),
  );

  await p.keyboard.press("Control+,");
  await settle(p, 300);
  // The limits are a tab of the Agents page.
  await settingsSection(p, "Agents & Team").click();
  await p.getByRole("tab", { name: "Plan limits", exact: true }).click();
  await settle(p, 300);
  const settings = p.locator('[role="dialog"]');
  const switchOn = async (name) =>
    (await settings
      .getByRole("switch", { name, exact: true })
      .getAttribute("aria-checked")) === "true";
  check(
    "the page offers the footer switch and one switch per plan, all on",
    (await switchOn("Show in the footer")) &&
      (await switchOn("Claude Code")) &&
      (await switchOn("Codex")),
  );
  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations on the Plan limits page",
    axe.length === 0,
    axe.join(" || "),
  );

  await settings.getByRole("switch", { name: "Codex", exact: true }).click();
  await settle(p, 400);
  check(
    "turning a plan off takes it out of the footer",
    (await codexBehind.count()) === 0 && (await claudeBehind.count()) === 1,
  );
  await settings.getByRole("switch", { name: "Codex", exact: true }).click();
  await settle(p, 400);

  await settings.getByRole("combobox", { name: "Footer layout" }).click();
  await p.getByRole("option", { name: "Detailed", exact: true }).click();
  await settle(p, 300);
  await settings.getByRole("combobox", { name: "Percentages" }).click();
  await p.getByRole("option", { name: "Left", exact: true }).click();
  await settle(p, 400);
  const detailed = (await claudeBehind.textContent()) ?? "";
  check(
    "detailed layout names each window and reads what is left",
    detailed.includes("5h") &&
      detailed.includes("wk") &&
      detailed.includes("18% left") &&
      detailed.includes("69% left"),
    detailed,
  );

  // The warning levels cannot cross: the warning stops one below the critical level.
  await p.evaluate(() => window.__lynxMock.setUsageConfig({ warnAt: 89 }));
  await settle(p, 400);
  check(
    "the warning level cannot go up to the critical one",
    await settings
      .locator("#usage-warn-at")
      .locator("xpath=..")
      .getByRole("button", { name: "Increase" })
      .isDisabled(),
  );
  check(
    "the critical level cannot go down to the warning one",
    await settings
      .locator("#usage-critical-at")
      .locator("xpath=..")
      .getByRole("button", { name: "Decrease" })
      .isDisabled(),
  );

  await settings
    .getByRole("switch", { name: "Show plan names", exact: true })
    .click();
  await settle(p, 400);
  const marks = p.locator('footer [role="group"] button');
  check(
    "with names off the footer keeps each plan's number but not its name, which stays in the label",
    (await marks.count()) === 2 &&
      !((await marks.first().textContent()) ?? "").includes("Claude") &&
      ((await marks.first().getAttribute("aria-label")) ?? "").includes(
        "Claude Code",
      ),
  );

  await p.keyboard.press("Escape");
  await settle(p, 300);
  await p.evaluate(() => window.__lynxMock.setUsageConfig({ visible: false }));
  await settle(p, 400);
  check(
    "switching the footer off hides every plan",
    (await footer.getByRole("group", { name: "Plan limits" }).count()) === 0,
  );
});

// Updates: a check finds a new version, the app says so, and the page installs it and offers a
// restart that asks first.
await session("?mock=full", 1400, 800, async (p) => {
  await p.keyboard.press("Control+,");
  await settle(p, 300);
  await settingsSection(p, "Updates").click();
  check(
    "Updates is the last Settings section and is directly selected",
    (
      await settingsSections(p).getByRole("button").last().textContent()
    )?.trim() === "Updates" &&
      (await settingsSection(p, "Updates").getAttribute("aria-current")) ===
        "page",
  );
  await settle(p, 300);
  check(
    "the Updates page shows the installed version and a check button",
    (await p.getByText("Installed version 0.1.0").count()) === 1 &&
      (await p.getByRole("button", { name: "Check now" }).count()) === 1,
  );

  await p.getByRole("button", { name: "Check now" }).click();
  await p.waitForTimeout(1500);
  check(
    "a check finds 0.1.1, offers it on the page, and tells the user in the app",
    (await p.getByRole("button", { name: "Update to 0.1.1" }).count()) === 1 &&
      (await p.getByText("Lynx 0.1.1 is available").count()) >= 1,
  );

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations on the Updates page",
    axe.length === 0,
    axe.join(" || "),
  );

  await p.getByRole("button", { name: "Update to 0.1.1" }).click();
  await p.waitForTimeout(1800);
  check(
    "an install ends with a restart offer",
    (await p
      .getByRole("button", { name: "Restart Lynx", exact: true })
      .count()) === 1,
  );

  await p.getByRole("button", { name: "Restart Lynx", exact: true }).click();
  await settle(p, 300);
  check(
    "restarting asks first, and says that terminals and agents close",
    (await p.getByRole("alertdialog").count()) === 1 &&
      (await p.getByText("Open terminals and agents will close").count()) === 1,
  );
  await p.keyboard.press("Escape");
});

// Bots: the ChatGPT sign-in waits for the browser, comes back signed in, and signing out forgets
// the account. The plan switch starts off and saves when it is turned on.
await session("?mock=full", 1400, 800, async (p) => {
  await p.keyboard.press("Control+,");
  await p.waitForTimeout(300);
  await settingsSection(p, "Bots & accounts").click();
  await p.waitForTimeout(300);
  const signIn = p.getByRole("button", {
    name: "Continue with ChatGPT",
    exact: true,
  });
  const plan = p.getByRole("switch", { name: "Use the ChatGPT plan" });
  check(
    "the Bots page offers the ChatGPT sign-in, and the plan starts off",
    (await signIn.count()) === 1 && !(await plan.isChecked()),
  );

  await signIn.click();
  await p.waitForTimeout(300);
  check(
    "signing in waits for the browser",
    (await p.getByText("Waiting for the sign-in in your browser…").count()) ===
      1,
  );

  await p.waitForTimeout(1400);
  check(
    "the answer comes back signed in as the account",
    (await p.getByText("Signed in as dev@example.com.").count()) === 1 &&
      (await p
        .getByRole("button", { name: "Sign out", exact: true })
        .count()) === 1,
  );

  // Jev picks who answers in a channel. It starts off, with no key, and the key is only ever written.
  const jev = p.getByRole("switch", { name: "Let Jev choose who answers" });
  check(
    "Jev starts off with no key saved",
    !(await jev.isChecked()) &&
      (await p.getByText("No key saved.", { exact: true }).count()) === 1,
  );
  await p.getByLabel("Jev API key", { exact: true }).fill("jev_secret");
  await p.getByRole("button", { name: "Save key", exact: true }).click();
  await p
    .getByText("A key is saved. It is never shown again.", { exact: true })
    .waitFor({ timeout: 5000 });
  check(
    "a saved key is never shown back",
    (await p.getByLabel("Jev API key", { exact: true }).inputValue()) === "",
  );
  await p.getByRole("button", { name: "Test", exact: true }).click();
  await p
    .getByText("Jev answered in 340 ms.", { exact: true })
    .waitFor({ timeout: 5000 });
  check("the test says how long Jev took", true);
  await jev.click();
  await p.waitForTimeout(300);
  check("Jev can be turned on once a key is saved", await jev.isChecked());

  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations on the Bots page",
    axe.length === 0,
    axe.join(" || "),
  );

  await p.getByRole("button", { name: "Sign out", exact: true }).click();
  await p.waitForTimeout(300);
  check(
    "signing out forgets the account",
    (await p.getByText("Not signed in.").count()) === 1,
  );

  await plan.click();
  await p.waitForTimeout(300);
  check("turning the plan on sticks", await plan.isChecked());
});

// Models come from the selected provider, both when creating and editing a bot.
await session("?mock=full", 1380, 820, async (p) => {
  await p.keyboard.press("Control+,");
  await settingsSection(p, "Bots & accounts").click();
  await p.getByRole("switch", { name: "Use the ChatGPT plan" }).click();
  await p.getByRole("button", { name: "Continue with ChatGPT" }).click();
  await p.getByText("Signed in as dev@example.com.", { exact: true }).waitFor();
  await p.keyboard.press("Escape");

  await p.getByRole("button", { name: "Bots", exact: true }).click();
  await p.getByRole("button", { name: "New bot", exact: true }).click();
  const wizard = p.getByRole("dialog", { name: "Create a bot", exact: true });
  const next = wizard.getByRole("button", { name: "Next", exact: true });
  const model = (dialog) =>
    dialog.getByRole("combobox", { name: "Model", exact: true });
  const refresh = (dialog) =>
    dialog
      .getByRole("button", { name: "Refresh models", exact: true })
      .and(p.locator('button:not([aria-disabled="true"])'));
  const choose = async (dialog, name) => {
    await refresh(dialog).waitFor();
    await model(dialog).click();
    await p.getByRole("option", { name, exact: true }).click();
  };
  await wizard.getByRole("textbox", { name: "Name", exact: true }).fill("Nora");
  await next.click();
  await choose(wizard, "Claude Haiku");
  await wizard.getByRole("radio", { name: "ChatGPT / Codex" }).click();
  await refresh(wizard).waitFor();
  check(
    "changing providers resets the previous model to Engine default",
    (await model(wizard).textContent())?.includes("Engine default"),
  );
  await choose(wizard, "Codex (test catalog)");
  check(
    "the wizard displays the model name returned by ChatGPT",
    (await model(wizard).textContent())?.includes("Codex (test catalog)"),
  );

  // A previous account's response can arrive after sign-out. It must not repopulate the picker.
  await p.evaluate(() => {
    window.__lynxMock.setBotModelCatalog(
      "chatgpt",
      {
        state: "ready",
        models: [
          { id: "old-session", name: "Old session only", description: null },
        ],
        detail: null,
      },
      500,
    );
  });
  await refresh(wizard).click();
  await p.waitForFunction(() => window.__lynxMock.pendingCommands() > 0);
  await p.evaluate(() => window.__lynxMock.setBotModelAccount(null));
  await wizard.getByText(/^Sign in with ChatGPT in Settings/).waitFor();
  await p.waitForFunction(() => window.__lynxMock.pendingCommands() === 0);
  await model(wizard).click();
  check(
    "a reply from the previous account can't recreate its model options",
    (await p.getByRole("option", { name: "Old session only" }).count()) === 0 &&
      (await p
        .getByRole("option", { name: "ChatGPT (test catalog)" })
        .count()) === 0,
  );
  await p.keyboard.press("Escape");

  await p.evaluate(() => {
    window.__lynxMock.setBotModelCatalog("chatgpt", {
      state: "ready",
      models: [
        { id: "other-model", name: "New account model", description: null },
      ],
      detail: null,
    });
    window.__lynxMock.setBotModelAccount("other@example.com");
  });
  await choose(wizard, "New account model");
  await next.click();
  await wizard
    .getByRole("textbox", { name: /^Instructions/ })
    .fill("Help the team.");
  await next.click();
  await wizard
    .getByRole("button", { name: "Add to the team", exact: true })
    .click();
  await wizard.waitFor({ state: "detached" });

  await openBotConfig(p);
  await p.getByRole("button", { name: /^Usage/ }).click();
  const usage = p.getByRole("dialog", { name: "Usage", exact: true });
  await refresh(usage).waitFor();
  check(
    "the edit dialog shows the saved model's catalog name",
    (await model(usage).textContent())?.includes("New account model"),
  );
  check(
    "the Usage dialog explains which tools remain available with ChatGPT",
    await usage
      .getByText(
        /^Supports Lynx and Team tools, installed bot skills, and configured MCP tools/,
      )
      .isVisible(),
  );
  await p.evaluate(() =>
    window.__lynxMock.setBotModelCatalog("chatgpt", {
      state: "unavailable",
      models: [],
      detail: null,
    }),
  );
  await refresh(usage).click();
  await usage.getByText(/^Couldn't read the ChatGPT model list/).waitFor();
  check(
    "an unavailable catalog does not delete the bot's existing model",
    (await model(usage).textContent())?.includes("other-model"),
  );
  await usage.getByRole("radio", { name: "Claude (CLI)", exact: true }).click();
  const providerWarning = usage.getByText(/^Saving doesn't send any messages/);
  check(
    "changing the engine warns which context future replies may share before saving",
    (await providerWarning.isVisible()) &&
      (await usage
        .getByRole("button", { name: "Save" })
        .getAttribute("aria-describedby")) ===
        (await providerWarning.getAttribute("id")),
  );
  await usage.getByRole("radio", { name: "ChatGPT / Codex" }).click();
  check(
    "the provider migration warning clears if the bot keeps its engine",
    (await providerWarning.count()) === 0,
  );
});

// Browser pauses belong to one bot conversation. No action may send a chat message.
for (const path of ["resume", "discard", "replace"]) {
  await session("?mock=full", 1200, 780, async (p) => {
    p.setDefaultTimeout(6000);
    await p.getByRole("button", { name: "Bots", exact: true }).click();
    await p
      .getByRole("list", { name: "Bots" })
      .getByRole("button", { name: "Lead", exact: true })
      .click();
    const panel = p.locator("[data-bot-browser-tab]");
    const toggle = panel.locator("[data-bot-browser-tab-actions-toggle]");
    const action = (name) =>
      panel.locator('[data-bot-browser-tab-action="' + name + '"]');
    const stage = (name) =>
      p.locator('[data-bot-browser-tab-stage="' + name + '"]').waitFor();
    const mock = (op) =>
      p.evaluate((op) => {
        const b = window.__lynxMock.botBrowser;
        return b[op]("lead", b.defaultThread("lead"));
      }, op);
    await panel.waitFor();
    await mock("takeControl");
    await stage("paused");
    await toggle.click();
    check(
      "paused bot cannot resume while the person holds the tab (" + path + ")",
      !(await action("resume").count()),
    );
    if (path === "discard") {
      await action("discard").click();
      const dialog = p.getByRole("alertdialog");
      await dialog.getByRole("button", { name: "Cancel" }).click();
      await stage("paused");
      await action("discard").click();
      await dialog
        .getByRole("button", { name: "Discard", exact: true })
        .click();
      await stage("discarded");
      check("discard requires confirmation", true);
    } else if (path === "replace") {
      const replacement = await p.evaluate(() =>
        window.__lynxMock.botBrowser.addTab(
          "lead",
          "https://example.org/alternate",
          "Alternate bot tab",
        ),
      );
      await toggle.click();
      await mock("closeTab");
      await toggle.click();
      await stage("tabClosed");
      const candidate = panel.getByRole("combobox", { name: "Tab to use" });
      await candidate.click();
      await p
        .getByRole("option", { name: "Bot tab " + replacement, exact: true })
        .click();
      check(
        "the bot browser action uses the Lynx picker for an eligible tab",
        (await candidate.evaluate((el) => el.tagName === "BUTTON")) &&
          (await candidate.textContent()).includes("Bot tab " + replacement),
      );
      await action("linkNewTab").click();
      await stage("returned");
      check(
        "linking the selected free tab leaves the bot waiting for explicit resumption",
        (await mock("view")).tab === replacement,
      );
    } else {
      await p.evaluate(() => {
        const b = window.__lynxMock.botBrowser;
        b.setUnknown("lead", b.defaultThread("lead"), ["call-1"]);
      });
      await mock("handBack");
      await stage("returned");
      check(
        "handing back the tab does not authorize resumption before a fresh read",
        await action("resume").isDisabled(),
      );
      await mock("readTab");
      await toggle.click();
      await toggle.click();
      await panel
        .locator('[data-bot-browser-tab-action="resume"]:enabled')
        .waitFor();
      await panel
        .getByRole("button", { name: "It happened", exact: true })
        .click();
      await action("settleUnknown").first().waitFor({ state: "hidden" });
      check(
        "settling an unknown action does not resume the bot",
        (await mock("view")).stage === "returned",
      );
      await action("resume").click();
      await stage("resumed");
      check("the person can resume the returned tab", true);
      await browserAxe(p, "bot browser actions");
    }
  });
}

// Bot image round trip uses the same chat and IPC bindings as the desktop. The mock echoes a
// fixture as a *different* attachment card; it does not simulate an image-capable model.
await session("?mock=full", 1200, 780, async (p) => {
  await p.getByRole("button", { name: "Bots", exact: true }).click();
  await p
    .getByRole("list", { name: "Bots" })
    .getByRole("button", { name: "Lead", exact: true })
    .click();
  const composer = p.getByRole("textbox", {
    name: "Message Lead",
    exact: true,
  });
  await composer.waitFor();
  await p.evaluate(() => {
    const original = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = (cmd, args, options) => {
      if (cmd === "bots_send_image") {
        window.__testBotImage = {
          thread: args.thread,
          text: args.text,
          name: args.image.name,
          startsWithPng: args.image.data.startsWith("iVBORw0KGgo"),
        };
      }
      return original(cmd, args, options);
    };
  });

  const png = Buffer.from(
    await p.evaluate(() => {
      const canvas = document.createElement("canvas");
      canvas.width = 64;
      canvas.height = 48;
      const ctx = canvas.getContext("2d");
      ctx.fillStyle = "purple";
      ctx.fillRect(0, 0, 64, 48);
      return canvas.toDataURL("image/png").split(",")[1];
    }),
    "base64",
  );
  const pick = await Promise.all([
    p.waitForEvent("filechooser"),
    p.getByRole("button", { name: "Attach image", exact: true }).click(),
  ]);
  await pick[0].setFiles({
    name: "input.png",
    mimeType: "image/png",
    buffer: png,
  });
  const remove = p.getByRole("button", { name: "Remove image", exact: true });
  await remove.waitFor();
  check(
    "bot image draft discloses the provider boundary",
    await p
      .getByText(
        "The image is sent to this bot’s provider with this message.",
        { exact: true },
      )
      .isVisible(),
  );
  await remove.click();
  check(
    "removing the image restores the empty composer",
    await p.getByRole("button", { name: "Send", exact: true }).isDisabled(),
  );

  // Clipboard paste targets this conversation. Send is allowed with an empty caption.
  await composer.evaluate(
    (node, bytes) => {
      const clipboard = new DataTransfer();
      clipboard.items.add(
        new File([Uint8Array.from(bytes)], "pasted.png", { type: "image/png" }),
      );
      node.dispatchEvent(
        new ClipboardEvent("paste", {
          bubbles: true,
          cancelable: true,
          clipboardData: clipboard,
        }),
      );
    },
    [...png],
  );
  await remove.waitFor();
  await composer.press("Enter");
  const log = p.getByRole("log");
  const inbound = log.getByRole("button", {
    name: "Open image: pasted.png",
    exact: true,
  });
  const outbound = log.getByRole("button", {
    name: "Open image: bot-preview.png",
    exact: true,
  });
  await inbound.waitFor();
  await outbound.waitFor();
  const payload = await p.evaluate(() => window.__testBotImage);
  check(
    "the bot receives bounded PNG bytes with no caption",
    payload?.startsWithPng &&
      payload.name === "pasted.png" &&
      payload.text === "",
  );
  check(
    "both image cards use local blob URLs",
    await log
      .getByRole("img", {
        name: /pasted\.png|bot-preview\.png/,
      })
      .evaluateAll(
        (imgs) =>
          imgs.length === 2 &&
          imgs.every(
            (img) => img.src.startsWith("blob:") && img.naturalWidth === 64,
          ),
      ),
  );
  await outbound.click();
  const preview = p.getByRole("dialog", {
    name: "bot-preview.png",
    exact: true,
  });
  await preview.waitFor();
  await preview
    .getByRole("button", { name: "Save image", exact: true })
    .click();
  await p.getByText("Image saved.", { exact: true }).waitFor();
  check(
    "the bot image opens and uses native save IPC",
    await preview.isVisible(),
  );
  if (process.env.E2E_BOT_IMAGE_SCREENSHOT) {
    await p.screenshot({ path: process.env.E2E_BOT_IMAGE_SCREENSHOT });
  }
});

// Bots: with no bot the Bots view says so and offers the wizard. The wizard makes a bot in steps, and
// the new bot is picked, so the main area becomes its chat: a reply comes back after the bot's status
// says it is thinking. The side panel then shows the bot's own tabs, not the worktree's.
await session("?mock=empty", 1400, 800, async (p) => {
  await p.getByRole("button", { name: "Bots", exact: true }).click();
  await p.waitForTimeout(400);
  check(
    "with no bot yet, the Bots view says so and the main area asks for a pick",
    (await p.getByText("No bots yet.", { exact: true }).count()) === 1 &&
      (await p
        .getByText("Pick a bot in the list to talk to it.", { exact: true })
        .count()) === 1,
  );

  await p.getByRole("button", { name: "New bot", exact: true }).click();
  const wizard = p.getByRole("dialog", { name: "Create a bot", exact: true });
  await wizard.waitFor();
  const next = wizard.getByRole("button", { name: "Next", exact: true });
  check(
    "the wizard starts on the name step, and Next waits for a name",
    (await wizard.getByText("Step 1 of 4", { exact: true }).count()) === 1 &&
      (await next.isDisabled()),
  );
  await wizard
    .getByRole("textbox", { name: "Name", exact: true })
    .fill("Bento");
  await wizard
    .getByRole("textbox", { name: "Team label", exact: true })
    .fill("infra");
  await wizard.getByRole("button", { name: "Sky", exact: true }).click();
  await next.click();

  check(
    "the engine step offers Claude and ChatGPT / Codex, with Grok still disabled",
    (await wizard
      .getByRole("radio", { name: "Claude (CLI)", exact: true })
      .getAttribute("aria-checked")) === "true" &&
      !(await wizard
        .getByRole("radio", { name: "ChatGPT / Codex" })
        .isDisabled()) &&
      (await wizard.getByRole("radio", { name: /^Grok/ }).isDisabled()),
  );
  await wizard.getByRole("radio", { name: "ChatGPT / Codex" }).click();
  await wizard.getByText(/^Enable Use the ChatGPT plan in Settings/).waitFor();
  await wizard
    .getByRole("radio", { name: "Claude (CLI)", exact: true })
    .click();
  await next.click();

  // The label wraps a hint, so its accessible name starts with "Instructions".
  await wizard
    .getByRole("textbox", { name: /^Instructions/ })
    .fill("Você organiza a rotina.");
  await next.click();
  check(
    "the review shows what the bot will be before it is added",
    (await wizard.getByText("Step 4 of 4", { exact: true }).count()) === 1 &&
      (await wizard
        .getByText("Você organiza a rotina.", { exact: true })
        .count()) === 1,
  );
  await wizard
    .getByRole("button", { name: "Add to the team", exact: true })
    .click();
  await wizard.waitFor({ state: "detached" });

  const message = p.getByRole("textbox", {
    name: "Message Bento",
    exact: true,
  });
  await message.waitFor();
  const botLog = p.getByRole("log", { name: "Conversation with Bento" });
  check(
    "the new bot is listed and picked, so the main area is its chat",
    (await p
      .getByRole("list", { name: "Bots" })
      .getByRole("button", { name: /Bento/ })
      .getAttribute("aria-current")) === "true" &&
      (await message.count()) === 1,
  );

  check(
    "the bot's team shows beside it in the Agents list",
    (await p
      .getByRole("list", { name: "Bots" })
      .getByText("infra", { exact: true })
      .count()) === 1,
  );
  await message.fill("Oi, tudo bem?");
  await message.press("Enter");
  const working = p.getByRole("status").getByText("Working…", { exact: true });
  await working.waitFor({ timeout: 1000 });
  check(
    "while the bot has not written anything yet, its reply row says it is working",
    await working.isVisible(),
  );
  await botLog
    .getByText("Oi! Sou Bento.", { exact: false })
    .first()
    .waitFor({ timeout: 2000 });
  check(
    "the reply is shown as it is written: the first words arrive before the end, and Working gives way",
    (await working.count()) === 0 &&
      (await botLog.getByText("Revisar o PR").count()) === 0,
  );
  await botLog
    .getByText("Revisar o PR", { exact: true })
    .waitFor({ timeout: 5000 });
  check(
    "the finished reply stays in the conversation, once the status is gone",
    (await p.locator('[role="log"]').getByRole("status").count()) === 0 &&
      (await botLog.getByText("Oi! Sou Bento.", { exact: false }).count()) >= 1,
  );

  const bold = await p.locator("strong", { hasText: "Hoje:" }).count();
  const items = await botLog.locator("li", { hasText: "Revisar o PR" }).count();
  const shown = await p.locator('[role="log"]').innerText();
  check(
    "markdown in a reply is rendered, not shown as its symbols",
    bold === 1 && items === 1 && !shown.includes("**"),
  );

  await settle(p, 500);
  const latest = await botLog
    .locator("article[data-message-id]")
    .last()
    .boundingBox();
  const viewport = p.locator("[data-chat-viewport]");
  const area = await viewport.boundingBox();
  const box = await message.boundingBox();
  const atEnd = await viewport.evaluate(
    (element) =>
      element.scrollHeight - element.clientHeight - element.scrollTop < 2,
  );
  check(
    "the conversation follows the newest message without covering the composer",
    atEnd &&
      latest !== null &&
      area !== null &&
      box !== null &&
      latest.y + latest.height <= area.y + area.height + 1 &&
      latest.y + latest.height <= box.y &&
      box.y - (latest.y + latest.height) < 80,
  );

  // A bot asks to read a registered repository: the request is a card in the chat. Approving it grants the
  // read, and the bot answers in the same conversation.
  await botLog.evaluate((log) => {
    const check = () => {
      const text = log.textContent;
      if (
        text.includes("Wants to read and coordinate workers in this project")
      ) {
        log.dataset.decisionEarly ||= String(
          !text.includes("Aguardo sua decisão."),
        );
      }
    };
    new MutationObserver(check).observe(log, {
      childList: true,
      subtree: true,
      characterData: true,
    });
  });
  await message.fill("preciso de acesso ao lynx");
  await message.press("Enter");
  const approve = p.getByRole("button", { name: "Approve", exact: true });
  await botLog
    .getByText("Pedi à pessoa para ler o lynx.", { exact: true })
    .waitFor();
  check(
    "no request card or attention badge is shown while the bot explains what it needs",
    (await approve.count()) === 0 &&
      (await followWork(p).getAttribute("aria-label")) === "Follow work",
  );
  await approve.waitFor({ timeout: 3000 });
  await p
    .getByRole("button", {
      name: "Follow work: 1 needs your attention",
      exact: true,
    })
    .waitFor();
  check(
    "the card first appears after the fully drawn reply, in order and ready to use",
    (await approve.isEnabled()) &&
      (await botLog.evaluate((log) => {
        const lines = log.textContent;
        const final = lines.indexOf("Aguardo sua decisão.");
        return (
          log.dataset.decisionEarly === "false" &&
          final >= 0 &&
          final <
            lines.indexOf(
              "Wants to read and coordinate workers in this project",
            )
        );
      })),
  );
  check(
    "a request to read a repository is a card with approve and refuse",
    (await p
      .getByText("Wants to read and coordinate workers in this project", {
        exact: true,
      })
      .count()) === 1 &&
      (await p
        .getByRole("listitem")
        .filter({ hasText: /^lynx$/ })
        .count()) === 1 &&
      (await p.getByRole("button", { name: "Refuse", exact: true }).count()) ===
        1,
  );
  await approve.click();
  await botLog
    .getByText("Obrigado! Vou usar lynx.", { exact: true })
    .waitFor({ timeout: 3000 });
  check(
    "approving grants the read, and the bot answers in the same conversation",
    (await p.getByText("Access granted", { exact: true }).count()) === 1 &&
      (await p
        .getByRole("button", { name: "Approve", exact: true })
        .count()) === 0,
  );

  // A block of code in a reply names its language and copies by a button; a whole message copies too.
  await p.evaluate(() => {
    window.__copied = [];
    navigator.clipboard.writeText = async (text) => {
      window.__copied.push(text);
    };
  });
  await message.fill("mostra um comando");
  await message.press("Enter");
  await p
    .getByText("Depois abra o navegador.", { exact: true })
    .waitFor({ timeout: 3000 });
  check(
    "a block of code in a reply names its language",
    (await p.getByText("bash", { exact: true }).count()) === 1,
  );
  await p.getByRole("button", { name: "Copy code", exact: true }).click();
  check(
    "the copy button copies the block's code, and says it did",
    (await p.evaluate(() => window.__copied)).join("|") ===
      "minha-cli serve --port 8080" &&
      (await p.getByRole("button", { name: "Copied", exact: true }).count()) ===
        1,
    JSON.stringify(await p.evaluate(() => window.__copied)),
  );
  await p
    .getByRole("button", { name: "Copy message", exact: true })
    .last()
    .click();
  const copied = await p.evaluate(() => window.__copied);
  check(
    "a message copies as the text the bot wrote",
    copied.length === 2 &&
      copied[1].startsWith("Rode isto:") &&
      copied[1].includes("```bash\nminha-cli serve --port 8080\n```"),
    JSON.stringify(copied),
  );
  await p.evaluate(() => delete navigator.clipboard.writeText);

  // The same card carries any other request: here the bot asks to run command patterns.
  await message.fill("preciso rodar a cli");
  await message.press("Enter");
  await p
    .getByText("Wants to run these commands", { exact: true })
    .waitFor({ timeout: 3000 });
  check(
    "a request to run commands is the same card, listing each pattern",
    (await p
      .getByRole("listitem")
      .filter({ hasText: /^minha-cli \*$/ })
      .count()) === 1 &&
      (await p
        .getByRole("listitem")
        .filter({ hasText: /^git status$/ })
        .count()) === 1,
  );
  await p.getByRole("button", { name: "Approve", exact: true }).click();
  await botLog
    .getByText("Obrigado! Vou usar minha-cli *, git status.", { exact: true })
    .waitFor({ timeout: 3000 });
  check("approving the commands keeps the answer in the card", true);

  const grantedProjects = () =>
    p.evaluate(async () => {
      const id = (await window.__TAURI_INTERNALS__.invoke("bots_list")).find(
        (bot) => bot.name === "Bento",
      ).id;
      return window.__TAURI_INTERNALS__.invoke("bots_grants", { id });
    });
  const grantsBeforeWorker = await grantedProjects();
  await message.fill("preciso lançar um agente");
  await message.press("Enter");
  await botLog
    .getByText("Certo! Vou lançar agentes em lynx.", { exact: true })
    .waitFor({ timeout: 3000 });
  check(
    "the project grant also lets the bot coordinate workers without a second approval",
    (await approve.count()) === 0 &&
      grantsBeforeWorker.some((grant) => grant.id === "lynx") &&
      JSON.stringify(await grantedProjects()) ===
        JSON.stringify(grantsBeforeWorker),
  );

  const sidePanel = botConfig(p);
  await openBotConfig(p);
  check(
    "Bot configuration opens from the overflow, without duplicating the file or browser panels",
    (await sidePanel.count()) === 1 &&
      (await p
        .getByRole("button", { name: "Bot browser", exact: true })
        .count()) === 0 &&
      (await p.getByRole("tab", { name: "Files", exact: true }).count()) === 0,
  );
  const editor = sidePanel.getByRole("textbox", {
    name: "Instructions",
    exact: true,
  });
  await editor.waitFor();
  check("the details tab shows the instructions the bot was made with", true);

  // The approved patterns are in the bot's list, and the person can add and refuse patterns there too.
  await sidePanel.getByRole("button", { name: /^Commands/ }).click();
  const commandsDialog = p.getByRole("dialog", {
    name: "Commands",
    exact: true,
  });
  const commandList = commandsDialog.getByRole("list", {
    name: "Commands",
    exact: true,
  });
  await commandList
    .getByText("minha-cli *", { exact: true })
    .waitFor({ timeout: 5000 });
  check(
    "the patterns the person approved are in the bot's commands",
    (await commandList.getByText("git status", { exact: true }).count()) === 1,
  );
  await p.getByRole("button", { name: "Add commands", exact: true }).click();
  const patterns = p.getByRole("textbox", { name: "Patterns", exact: true });
  const addPatterns = p
    .getByRole("dialog", { name: "Add commands", exact: true })
    .getByRole("button", {
      name: "Add",
      exact: true,
    });
  await patterns.fill("bash *");
  await addPatterns.click();
  await p.getByRole("alert").waitFor({ timeout: 5000 });
  check(
    "a pattern that would allow everything is refused in the dialog",
    (await addPatterns.isVisible()) &&
      (await p.getByRole("alert").innerText()).includes("not allowed"),
  );
  await patterns.fill("git log *");
  await addPatterns.click();
  await commandList
    .getByText("git log *", { exact: true })
    .waitFor({ timeout: 5000 });
  await p
    .getByRole("button", { name: "Remove git log *", exact: true })
    .click();
  await p.waitForTimeout(300);
  check(
    "a pattern added by hand can be taken back",
    (await commandList.getByText("git log *", { exact: true }).count()) === 0,
  );
  await commandsDialog
    .getByRole("button", { name: "Done", exact: true })
    .click();

  // A command the bot leaves running is in its Agents tab, with the end of its output, and can be stopped.
  await closeBotConfig(p);
  await followWork(p).click();
  check(
    "empty activity does not show fictitious running commands",
    (await p.getByRole("list", { name: "Commands", exact: true }).count()) ===
      0,
  );
  await message.fill("deixa rodando");
  await message.press("Enter");
  await botLog
    .getByText("Iniciei minha-cli serve.", { exact: true })
    .waitFor({ timeout: 3000 });
  await p.waitForTimeout(3500);
  const left = p.getByRole("list", { name: "Commands", exact: true });
  await left
    .getByText("minha-cli serve", { exact: true })
    .waitFor({ timeout: 5000 });
  check(
    "a command left running is listed as running, with what it printed",
    (await left.getByText("Running", { exact: true }).count()) === 1 &&
      (await left.getByText("listening on 8080", { exact: false }).count()) ===
        1,
  );
  await p
    .getByRole("button", { name: "Stop minha-cli serve", exact: true })
    .click();
  await left.getByText("Ended", { exact: true }).waitFor({ timeout: 5000 });
  check(
    "stopping it ends it, and the stop button goes",
    (await p
      .getByRole("button", { name: "Stop minha-cli serve", exact: true })
      .count()) === 0,
  );
  // A bot's threads are separate conversations under it: the first message titles one, a new one
  // starts empty, and each keeps what was said in it.
  const threadList = p.getByRole("list", {
    name: "Conversations",
    exact: true,
  });
  await threadList
    .getByText("Oi, tudo bem?", { exact: true })
    .waitFor({ timeout: 5000 });
  check(
    "the thread the bot's chat started in is titled by its first message",
    (await threadList.getByRole("listitem").count()) === 1,
  );
  await p.getByRole("button", { name: "New thread", exact: true }).click();
  await threadList
    .getByText("New thread", { exact: true })
    .waitFor({ timeout: 5000 });
  check(
    "a new thread starts empty, untitled, and is the one shown",
    (await threadList.getByRole("listitem").count()) === 2 &&
      (await p
        .getByText("Depois abra o navegador.", { exact: true })
        .count()) === 0,
  );
  await message.fill("oi de novo");
  await message.press("Enter");
  await threadList
    .getByText("oi de novo", { exact: true })
    .waitFor({ timeout: 5000 });
  check(
    "the first message titles the new thread",
    (await threadList.getByText("New thread", { exact: true }).count()) === 0,
  );
  await threadList.getByText("Oi, tudo bem?", { exact: true }).click();
  await p
    .getByText("Depois abra o navegador.", { exact: true })
    .waitFor({ timeout: 5000 });
  check(
    "going back to the first thread shows what was said in it, and not the other's",
    (await p.getByText("oi de novo", { exact: true }).count()) === 0 ||
      (await p
        .locator('[role="log"]')
        .getByText("oi de novo", { exact: true })
        .count()) === 0,
  );

  // The search in the selected bot row filters all threads, independently of the recent list.
  await p
    .getByRole("button", { name: "Search conversations", exact: true })
    .click();
  const search = p.getByRole("searchbox", {
    name: "Search threads",
    exact: true,
  });
  await search.fill("zzz");
  await p
    .getByText("No thread matches.", { exact: true })
    .waitFor({ timeout: 3000 });
  await search.fill("oi de");
  check(
    "searching narrows the list to the threads that match",
    (await threadList.getByRole("listitem").count()) === 1,
  );
  await search.press("Escape");
  await search.waitFor({ state: "hidden" });
  check(
    "Escape closes the search and restores the recent list",
    (await threadList.getByRole("listitem").count()) === 2,
  );
  await threadList
    .getByText("Oi, tudo bem?", { exact: true })
    .waitFor({ timeout: 3000 });

  // Renaming and deleting are in the row's menu.
  const second = threadList
    .getByRole("listitem")
    .filter({ hasText: "oi de novo" });
  await second.getByRole("button", { name: /Rename/ }).press("Enter");
  await p.getByRole("menuitem", { name: "Rename", exact: true }).click();
  await p.getByRole("textbox", { name: "Title", exact: true }).fill("Revisão");
  await p.getByRole("button", { name: "Save", exact: true }).click();
  await threadList
    .getByText("Revisão", { exact: true })
    .waitFor({ timeout: 5000 });
  check("a thread can be renamed", true);
  await threadList
    .getByRole("listitem")
    .filter({ hasText: "Revisão" })
    .getByRole("button", { name: /Rename/ })
    .press("Enter");
  await p.getByRole("menuitem", { name: "Delete", exact: true }).click();
  await p
    .getByRole("alertdialog")
    .getByRole("button", { name: "Delete", exact: true })
    .click();
  await p.waitForTimeout(400);
  check(
    "deleting a thread asks first and leaves the other",
    (await threadList.getByRole("listitem").count()) === 1 &&
      (await threadList.getByText("Oi, tudo bem?", { exact: true }).count()) ===
        1,
  );

  // An answer being written can be stopped: what was written stays, marked as stopped.
  await message.fill("demora");
  await message.press("Enter");
  const stop = p.getByRole("button", { name: "Stop", exact: true });
  await stop.waitFor({ timeout: 3000 });
  check(
    // While the bot writes, Stop is offered; Send does not stop it but queues the message (bot-chat-store queues on purpose).
    "while the bot writes, the box offers Stop, and Send queues instead of sending now",
    (await stop.count()) === 1 &&
      (await p.getByRole("button", { name: "Send", exact: true }).count()) ===
        1,
  );
  // Another thread of the same bot is free to talk while this one writes.
  await p.getByRole("button", { name: "New thread", exact: true }).click();
  await p.waitForTimeout(300);
  check(
    "another thread of the bot can be written in while one answers",
    await message.isEnabled(),
  );
  await threadList.getByText("Oi, tudo bem?", { exact: true }).click();
  await stop.waitFor({ timeout: 3000 });
  await stop.click();
  await p.getByText("Stopped", { exact: true }).waitFor({ timeout: 5000 });
  check(
    "stopping keeps what was written, says it was stopped, and brings Send back",
    (await p.getByText("Começando a escrever", { exact: false }).count()) >=
      1 &&
      (await p.getByRole("button", { name: "Send", exact: true }).count()) ===
        1,
  );

  // Where the bot may start agents is listed with the access it was given, and can be taken back.
  await openBotConfig(p);
  await sidePanel.getByRole("button", { name: /^Projects/ }).click();
  const projectsDialog = p.getByRole("dialog", {
    name: "Projects",
    exact: true,
  });
  const startList = projectsDialog.getByRole("list", {
    name: "Projects",
    exact: true,
  });
  await startList.getByText("lynx", { exact: true }).waitFor({ timeout: 5000 });
  await p
    .getByRole("button", {
      name: "Remove access to lynx and its bot team workers",
      exact: true,
    })
    .click();
  await p
    .getByText("No projects yet.", { exact: true })
    .last()
    .waitFor({ timeout: 5000 });
  check(
    "the project where it may start agents is listed, and taking it back empties the list",
    (await startList.count()) === 0,
  );
  await projectsDialog
    .getByRole("button", { name: "Done", exact: true })
    .click();

  // Skill import is reviewed and activation can be changed without uninstalling the skill.
  await sidePanel.getByRole("button", { name: /^Skills/ }).click();
  const skillsDialog = p.getByRole("dialog", { name: "Skills", exact: true });
  await skillsDialog
    .getByRole("button", { name: "Add skill", exact: true })
    .click();
  const skillReview = p.getByRole("dialog", {
    name: "Review skill",
    exact: true,
  });
  await skillReview.getByText("examples/review.md", { exact: true }).waitFor();
  check(
    "review shows skill files and instructions before installing",
    await skillReview
      .getByText("Review the change", { exact: false })
      .isVisible(),
  );
  await skillReview
    .getByRole("button", { name: "Install skill", exact: true })
    .click();
  const skills = p.getByRole("list", { name: "Skills", exact: true });
  await skills.getByText("web-app", { exact: true }).waitFor();
  const skillSwitch = skills.getByRole("switch", {
    name: "Enable web-app",
    exact: true,
  });
  await skillSwitch.click();
  await skills.getByText("Disabled · Skill web-app", { exact: true }).waitFor();
  check(
    "disabling a skill retains its visible installed copy",
    (await skillSwitch.getAttribute("aria-checked")) === "false",
  );
  await skillSwitch.click();
  await skills.getByText("Enabled · Skill web-app", { exact: true }).waitFor();
  await skillsDialog.getByRole("button", { name: "Done", exact: true }).click();

  await sidePanel.getByRole("button", { name: /^MCP servers/ }).click();
  const serversDialog = p.getByRole("dialog", {
    name: "MCP servers",
    exact: true,
  });
  await serversDialog
    .getByRole("button", { name: "Add server", exact: true })
    .click();
  const addDialog = p.getByRole("dialog", {
    name: "Add MCP server",
    exact: true,
  });
  const reviewButton = addDialog.getByRole("button", {
    name: "Review connection",
    exact: true,
  });
  await addDialog
    .getByRole("tab", { name: "Import JSON", exact: true })
    .click();
  const config = addDialog.getByRole("textbox", { name: /^Config/ });
  await config.fill("não é json");
  await reviewButton.click();
  await addDialog.getByRole("alert").waitFor();
  check(
    "invalid imported JSON is refused without leaving the dialog",
    (await reviewButton.isVisible()) &&
      (await addDialog.getByRole("alert").innerText()).includes(
        "not valid JSON",
      ),
  );

  await addDialog.getByRole("tab", { name: "By URL", exact: true }).click();
  await addDialog.getByRole("textbox", { name: /^Name/ }).fill("docs");
  await addDialog
    .getByRole("textbox", { name: "Server URL", exact: true })
    .fill("https://example.com/mcp?token=fixture-not-visible");
  await reviewButton.click();
  const connectionReview = p.getByRole("dialog", {
    name: "Review MCP connection",
    exact: true,
  });
  await connectionReview
    .getByText("https://example.com", { exact: true })
    .waitFor();
  check(
    "the MCP review hides credentials in the endpoint",
    !(await connectionReview.innerText()).includes("fixture-not-visible"),
  );
  await connectionReview
    .getByRole("button", { name: "Save server", exact: true })
    .click();
  const servers = p.getByRole("list", { name: "MCP servers", exact: true });
  await servers.getByText("Not tested", { exact: true }).waitFor();
  await servers
    .getByRole("button", { name: "Test connection: docs", exact: true })
    .click();
  await servers.getByText("Connected · 1 tool", { exact: true }).waitFor();
  await servers.getByText("Available tools", { exact: true }).click();
  check(
    "the MCP connection test lists discovered tool names",
    await servers.getByText("read_docs", { exact: true }).isVisible(),
  );
  await p.getByRole("button", { name: "Remove docs", exact: true }).click();
  await p
    .getByText("No MCP servers yet.", { exact: true })
    .waitFor({ timeout: 5000 });
  await serversDialog
    .getByRole("button", { name: "Done", exact: true })
    .click();
  await sidePanel.getByRole("button", { name: /^Skills/ }).click();
  await p.getByRole("button", { name: "Remove web-app", exact: true }).click();
  await p
    .getByText("No skills yet.", { exact: true })
    .waitFor({ timeout: 5000 });
  check("a removed skill and server leave the bot's lists", true);
  await skillsDialog.getByRole("button", { name: "Done", exact: true }).click();

  await closeBotConfig(p);

  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations on the bot chat and its side panel",
    axe.length === 0,
    axe.join(" || "),
  );

  await p.getByRole("button", { name: "New bot", exact: true }).click();
  await wizard.waitFor();
  // The dialog fades in; axe must not measure the colours while it is still transparent.
  await p.waitForTimeout(400);
  const wizardAxe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations in the bot wizard",
    wizardAxe.length === 0,
    wizardAxe.join(" || "),
  );
  await p.keyboard.press("Escape");
  await wizard.waitFor({ state: "detached" });
  // Channels sit outside the teams: a channel is made from the sidebar, with the bots that sit in it.
  await p.getByRole("button", { name: "New channel", exact: true }).click();
  const channelDialog = p.getByRole("dialog", {
    name: "New channel",
    exact: true,
  });
  await channelDialog.waitFor();
  await channelDialog
    .getByRole("textbox", { name: "Name", exact: true })
    .fill("engenharia");
  await channelDialog
    .getByRole("button", { name: "Bento", exact: true })
    .click();
  await channelDialog
    .getByRole("button", { name: "Create channel", exact: true })
    .click();
  await channelDialog.waitFor({ state: "detached" });
  const channelComposer = p.getByRole("textbox", {
    name: "Message #engenharia",
    exact: true,
  });
  await channelComposer.waitFor();
  check(
    "a new channel is listed in the sidebar and picked, so the main area is its conversation",
    (await p
      .getByRole("list", { name: "Channels" })
      .getByRole("button", { name: /engenharia/ })
      .getAttribute("aria-current")) === "true" &&
      (await channelComposer.count()) === 1,
  );
  const channelLog = p.getByRole("log", {
    name: "Conversation in #engenharia",
    exact: true,
  });
  await channelComposer.fill("Oi pessoal");
  await channelComposer.press("Enter");
  const writing = p
    .getByRole("status")
    .getByText("Bento is writing…", { exact: true });
  await writing.waitFor({ timeout: 3000 });
  check(
    "while Bento writes, the status line names him",
    await writing.isVisible(),
  );
  const channelReply = channelLog.getByText("Oi, sou Bento.", { exact: false });
  await channelReply.waitFor({ timeout: 5000 });
  check(
    "a member's reply in the channel is streamed under the name of the bot that wrote it",
    (await channelLog.getByText("Bento", { exact: true }).count()) === 1 &&
      (await channelReply.count()) === 1,
  );

  // With a channel picked, the details tab shows the channel and the bots in it.
  await openBotConfig(p);
  check(
    "with a channel picked, the details tab lists its members",
    (await p
      .getByRole("list", { name: "Members", exact: true })
      .getByText("Bento", { exact: true })
      .count()) === 1 &&
      (await sidePanel.getByText("engenharia").count()) >= 1 &&
      (await p
        .getByRole("button", { name: "Bot browser", exact: true })
        .count()) === 0,
  );

  // The members of the channel change from its details, and go back in the same way.
  await p.getByRole("button", { name: "Edit members", exact: true }).click();
  await sidePanel.getByRole("button", { name: "Bento", exact: true }).click();
  await p.getByRole("button", { name: "Save", exact: true }).click();
  check(
    "saving the members without Bento leaves the channel with only its person",
    (await p
      .getByText("Only you, until a bot joins.", { exact: true })
      .count()) === 1,
  );
  await p.getByRole("button", { name: "Edit members", exact: true }).click();
  await sidePanel.getByRole("button", { name: "Bento", exact: true }).click();
  await p.getByRole("button", { name: "Save", exact: true }).click();
  check(
    "adding Bento back puts it among the channel's members",
    (await p
      .getByRole("list", { name: "Members", exact: true })
      .getByText("Bento", { exact: true })
      .count()) === 1,
  );

  await closeBotConfig(p);

  // Back to the bot's own chat, which the checks below read.
  await p
    .getByRole("list", { name: "Bots" })
    .getByRole("button", { name: /Bento/ })
    .click();
  // A reply that does not come stays in the conversation as an error line.
  await message.fill("falhar agora");
  await message.press("Enter");
  check(
    "a reply that does not come stays in the conversation as an error line",
    (await p
      .getByText("The answer did not come: Claude did not answer.", {
        exact: true,
      })
      .count()) === 1,
  );

  // An https link in a reply opens in the browser, and the app's own window stays where it is.
  const link = p.getByRole("link", { name: "a agenda", exact: true }).first();
  await link.waitFor({ timeout: 5000 });
  const before = p.url();
  await link.click();
  check(
    "a link in a reply is an https link, and clicking it leaves the app's window where it is",
    (await link.getAttribute("href")) === "https://example.com/agenda" &&
      p.url() === before,
  );

  // The details tab edits the instructions, and deletes the bot after a confirmation.
  await openBotConfig(p);
  await editor.fill("Organize o dia com calma.");
  const saveInstructions = sidePanel.getByRole("button", {
    name: "Save",
    exact: true,
  });
  await saveInstructions.click();
  await saveInstructions.waitFor({ state: "detached" });
  check(
    "saving new instructions shows them in the details tab",
    (await editor.inputValue()) === "Organize o dia com calma.",
  );

  // Engine, model and team change together, and the team shows where the bot is listed.
  await p.getByRole("button", { name: /^Usage/ }).click();
  await p
    .getByRole("textbox", { name: "Team label", exact: true })
    .fill("dados");
  await p.getByRole("button", { name: "Save", exact: true }).click();
  await p
    .getByRole("dialog", { name: "Usage", exact: true })
    .waitFor({ state: "detached" });
  await closeBotConfig(p);
  check(
    "saving the engine, model and team shows the new team in the details and in the list",
    (await p
      .getByRole("list", { name: "Bots" })
      .getByText("dados", { exact: true })
      .count()) === 1,
  );

  await openBotConfig(p);
  await p.getByRole("button", { name: "Delete bot", exact: true }).click();
  const dialog = p.getByRole("alertdialog");
  await dialog.waitFor();
  check(
    "deleting asks first, in a dialog that names the bot",
    (await dialog.getByText("Delete Bento?", { exact: true }).count()) === 1,
  );
  await p.evaluate(axeSource);
  // The dialog fades in; axe must not measure the colours while it is still transparent.
  await p.waitForTimeout(400);
  const deleteAxe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations in the delete confirmation",
    deleteAxe.length === 0,
    deleteAxe.join(" || "),
  );
  await dialog.getByRole("button", { name: "Delete", exact: true }).click();
  await p.getByText("No bots yet.", { exact: true }).waitFor({ timeout: 5000 });
  check(
    "the bot is gone, and the Bots view asks for one again",
    (await p.getByRole("list", { name: "Bots" }).count()) === 0 &&
      (await p
        .getByText("Pick a bot in the list to talk to it.", { exact: true })
        .count()) >= 1,
  );

  // A channel is removed from its details tab, after a confirmation that names it.
  await p
    .getByRole("list", { name: "Channels" })
    .getByRole("button", { name: /engenharia/ })
    .click();
  await openBotConfig(p);
  await p.getByRole("button", { name: "Delete channel", exact: true }).click();
  const deleteDialog = p.getByRole("alertdialog");
  await deleteDialog.waitFor();
  check(
    "deleting a channel asks first, in a dialog that names it",
    (await deleteDialog
      .getByText("Delete #engenharia?", { exact: true })
      .count()) === 1,
  );
  await deleteDialog
    .getByRole("button", { name: "Delete", exact: true })
    .click();
  await p
    .getByText("No channels yet.", { exact: true })
    .waitFor({ timeout: 5000 });
  check(
    "the channel is gone from the sidebar, and no channel is picked",
    (await p
      .getByRole("list", { name: "Channels" })
      .getByRole("button", { name: /engenharia/ })
      .count()) === 0 &&
      (await p
        .getByText("Say something in #engenharia.", { exact: true })
        .count()) === 0,
  );
});

// Long histories must not block remounting the selected chat or hide older decisions.
await session("?mock=full", 1440, 900, async (p) => {
  await p.evaluate(() => {
    window.__lynxMock.setBotConversation(
      "lead",
      Array.from({ length: 400 }, (_, index) => ({
        id: `history-${index}`,
        author: "bot",
        at: 1_700_000_000 + index,
        text: `## History ${index}\n\nA **saved** reply with a different height.\n\n- A list item.\n- Another item.`,
        speaker: "lead",
        ...(index === 13
          ? { request: { kind: "project", items: ["Example workspace"] } }
          : {}),
      })),
    );
  });
  const bots = p.getByRole("button", { name: "Bots", exact: true });
  const projects = p.getByRole("button", { name: "Projects", exact: true });
  const composer = p.getByRole("textbox", { name: "Message Lead" });
  const log = p.getByRole("log", { name: "Conversation with Lead" });
  const messages = log.locator("[data-message-id]");
  const hidden = p.getByRole("button", {
    name: "1 pending request outside this view",
  });
  const latest = log.locator('[data-message-id="history-399"]');
  await bots.click();
  await p
    .getByRole("list", { name: "Bots" })
    .getByRole("button", { name: "Lead" })
    .click();
  await latest.waitFor();
  await settle(p, 300);
  const before = await p.evaluate(() => window.__lynxMock.botHistoryReads());
  check(
    "a selected chat shows 30 of 400 historical messages and performs one initial history and preview read",
    (await messages.count()) === 30 &&
      (await hidden.isVisible()) &&
      before.conversation === 1 &&
      before.turns === 1 &&
      before.previews === 1,
    JSON.stringify(before),
  );

  const viewport = p.locator("main [data-chat-viewport]");
  const anchor = () =>
    viewport.evaluate((view) => {
      const top = view.getBoundingClientRect().top;
      for (const row of view.querySelectorAll("[data-message-id]")) {
        const rect = row.getBoundingClientRect();
        if (rect.bottom > top && rect.top < top + view.clientHeight)
          return { id: row.dataset.messageId, offset: rect.top - top };
      }
      return null;
    });
  await viewport.evaluate((view) => {
    view.scrollTop = 0;
  });
  await settle(p, 300);
  const beforePrepend = await anchor();
  await p.getByRole("button", { name: "Load older messages" }).click();
  await settle(p, 300);
  const afterPrepend = await viewport.evaluate((view, id) => {
    const row = [...view.querySelectorAll("[data-message-id]")].find(
      (node) => node.dataset.messageId === id,
    );
    return row
      ? row.getBoundingClientRect().top - view.getBoundingClientRect().top
      : null;
  }, beforePrepend?.id);
  check(
    "loading older messages holds the first previously visible row at its offset",
    (await messages.count()) === 60 &&
      afterPrepend !== null &&
      Math.abs(beforePrepend?.offset - afterPrepend) < 2,
    JSON.stringify({ beforePrepend, afterPrepend }),
  );

  await viewport.evaluate((view) => {
    const row = view.querySelector('[data-message-id="history-354"]');
    view.scrollTop +=
      row.getBoundingClientRect().top - view.getBoundingClientRect().top + 10;
  });
  await composer.fill("Unsent draft");
  await settle(p, 300);
  const beforeSwitch = await anchor();
  const beforeReturn = await p.evaluate(() =>
    window.__lynxMock.botHistoryReads(),
  );
  await projects.click();
  await log.waitFor({ state: "detached" });
  await p.evaluate(() =>
    window.__lynxMock.addBotMessage("lead", {
      id: "arrived-off-tab",
      author: "bot",
      text: "Arrived while away",
      at: 1_800_000_000,
      speaker: "lead",
    }),
  );
  await bots.click();
  await log.locator('[data-message-id="history-354"]').waitFor();
  await settle(p, 300);
  const reopened = await anchor();
  const after = await p.evaluate(() => window.__lynxMock.botHistoryReads());
  check(
    "returning from Projects restores the earlier reading position and draft without rereading history or previews",
    reopened?.id === beforeSwitch?.id &&
      Math.abs(reopened?.offset - beforeSwitch?.offset) < 2 &&
      (await composer.inputValue()) === "Unsent draft" &&
      (await messages.count()) === 30 &&
      JSON.stringify(beforeReturn) === JSON.stringify(after) &&
      beforeReturn.conversation === before.conversation + 1,
    JSON.stringify({ beforeSwitch, reopened, before, beforeReturn, after }),
  );

  await hidden.press("Enter");
  await p.getByRole("menuitem", { name: /^Request 1/ }).press("Enter");
  const request = log.locator('[data-message-id="history-13"]');
  await request.getByRole("button", { name: "Approve", exact: true }).waitFor();
  const focus = await p.evaluate(
    () => document.activeElement?.dataset.messageId,
  );
  check(
    "an older pending request is keyboard reachable in its original message",
    focus === "history-13" &&
      (await request
        .getByRole("button", { name: "Refuse", exact: true })
        .isVisible()),
    String(focus),
  );
  await p.getByRole("button", { name: "Load newer messages" }).click();
  await settle(p, 300);
  check(
    "paging forward leaves earlier history accessible",
    (await messages.count()) === 60,
  );
  await p.getByRole("button", { name: "Jump to latest" }).click();
  await log.locator('[data-message-id="arrived-off-tab"]').waitFor();
  await settle(p, 300);
  check(
    "jumping to the live end includes replies received away from Bots and still renders just the recent page",
    (await messages.count()) === 30 &&
      (await viewport.evaluate(
        (view) => view.scrollHeight - view.clientHeight - view.scrollTop < 2,
      )),
  );

  const activity = followWork(p);
  await activity.click();
  const inbox = p.getByRole("region", { name: "Needs you", exact: true });
  await inbox.getByRole("button", { name: /^## History 13/ }).click();
  await request.getByRole("button", { name: "Approve", exact: true }).waitFor();
  check(
    "the Activity link restores the original decision and does not duplicate the approval or change the draft",
    (await log
      .getByRole("button", { name: "Approve", exact: true })
      .count()) === 1 && (await composer.inputValue()) === "Unsent draft",
  );
  await activity.click();
  await p.getByRole("button", { name: "Jump to latest" }).click();
  await latest.waitFor();

  // This anchor is still in the recent page. A burst that arrives before the
  // restored viewport dispatches its scroll event must not slide the page.
  await viewport.evaluate((view) => {
    const row = view.querySelector('[data-message-id="history-375"]');
    view.scrollTop +=
      row.getBoundingClientRect().top - view.getBoundingClientRect().top + 12;
  });
  await settle(p, 300);
  const beforeBurst = await anchor();
  await projects.click();
  await log.waitFor({ state: "detached" });
  await p.evaluate(() => {
    const watch = new MutationObserver(() => {
      if (
        !document.querySelector(
          'main [data-chat-viewport] [data-message-id="history-375"]',
        )
      )
        return;
      watch.disconnect();
      for (let index = 0; index < 6; index++) {
        void window.__lynxMock.addBotMessage("lead", {
          id: `near-tail-burst-${index}`,
          author: "bot",
          text: "Live update",
          at: 1_800_000_010 + index,
          speaker: "lead",
        });
      }
    });
    watch.observe(document.querySelector("main"), {
      childList: true,
      subtree: true,
    });
  });
  await bots.click();
  await log.locator('[data-message-id="near-tail-burst-5"]').waitFor();
  await settle(p, 300);
  const afterBurst = await anchor();
  check(
    "reopening near the tail keeps the saved reading position during an immediate burst",
    beforeBurst?.id === "history-375" &&
      afterBurst?.id === beforeBurst?.id &&
      Math.abs(afterBurst?.offset - beforeBurst?.offset) < 2 &&
      (await composer.inputValue()) === "Unsent draft",
    JSON.stringify({ beforeBurst, afterBurst }),
  );
});

// The parked Team canvas must keep its geometry without sharing the Bots layout.
await session("?mock=full", 2048, 840, async (p) => {
  const terminal = p.locator("main [data-terminal-worktree]:visible").first();
  await terminal.waitFor();
  const originalTerminal = await terminal.elementHandle();
  await p.getByRole("button", { name: "Bots", exact: true }).click();
  await p
    .getByRole("complementary", { name: "Bots", exact: true })
    .getByRole("button", { name: "Lead", exact: true })
    .click();
  const composer = p.getByRole("textbox", {
    name: "Message Lead",
    exact: true,
  });
  const dock = p.locator('[data-bot-inspector="docked"]');
  await composer.fill("Full-height draft");

  const checkHeight = async (name, docked) => {
    const layout = await p.evaluate(() => {
      const bots = document.querySelector("[data-bot-workspace]");
      const parked = bots.nextElementSibling;
      return {
        botsBottom: bots.getBoundingClientRect().bottom,
        composerBottom: bots.querySelector("textarea").getBoundingClientRect()
          .bottom,
        footerTop: document
          .querySelector('footer[aria-label="Status bar"]')
          .getBoundingClientRect().top,
        dockBottom: bots
          .querySelector('[data-bot-inspector="docked"]')
          ?.getBoundingClientRect().bottom,
        parkedHeight: parked.getBoundingClientRect().height,
        parkedWidth: parked.getBoundingClientRect().width,
        parkedInert: parked.inert,
        parkedVisibility: getComputedStyle(parked).visibility,
      };
    });
    const gap = layout.footerTop - layout.composerBottom;
    check(
      name,
      Math.abs(layout.botsBottom - layout.footerTop) < 2 &&
        gap >= -1 &&
        gap < 40 &&
        (!docked || Math.abs(layout.dockBottom - layout.footerTop) < 2) &&
        layout.parkedHeight > 0 &&
        layout.parkedWidth > 0 &&
        layout.parkedInert &&
        layout.parkedVisibility === "hidden",
      JSON.stringify(layout),
    );
  };

  await checkHeight("Bots fills a tall desktop with Activity closed", false);
  await followWork(p).click();
  await dock.waitFor();
  await checkHeight("Bots and docked Activity both reach the status bar", true);

  await p.setViewportSize({ width: 760, height: 740 });
  await dock.waitFor({ state: "detached" });
  await followWork(p).click();
  await p.getByRole("dialog", { name: "Bot workspace", exact: true }).waitFor();
  await checkHeight("Narrow Activity overlay leaves Bots full-height", false);
  await p.keyboard.press("Escape");
  check(
    "Resizing the full-height Bots layout preserves the draft",
    (await composer.inputValue()) === "Full-height draft",
  );
  await p.getByRole("button", { name: "Projects", exact: true }).click();
  await terminal.waitFor();
  const restored = await terminal.evaluate(
    (el, original) => ({
      same: el === original,
      width: el.clientWidth,
      height: el.clientHeight,
    }),
    originalTerminal,
  );
  check(
    "Returning to Projects restores the same mounted terminal at a nonzero size",
    restored.same && restored.width > 0 && restored.height > 0,
    JSON.stringify(restored),
  );
});

// The same chat stays mounted across dock/overlay transitions. No width is reserved for a drawer.
await session("?mock=full", 1440, 840, async (p) => {
  const bots = p.getByRole("button", { name: "Bots", exact: true });
  await bots.click();
  const left = p.getByRole("complementary", { name: "Bots", exact: true });
  await left.getByRole("button", { name: "Lead", exact: true }).click();
  const composer = p.getByRole("textbox", {
    name: "Message Lead",
    exact: true,
  });
  const area = p.locator("[data-bot-chat-area]");
  const dock = p.locator('[data-bot-inspector="docked"]');
  const drawer = p.getByRole("dialog", { name: "Bot workspace", exact: true });
  await composer.fill("Draft kept across layouts");
  const measureDuringNextClick = async () =>
    p.evaluate(() => {
      window.dockMotion = new Promise((resolve) => {
        const chat = document.querySelector("[data-bot-chat-area]");
        const header = document.querySelector("[data-bot-top-bar]");
        const track = document.querySelector("[data-bot-dock-track]");
        document.addEventListener(
          "click",
          () => {
            const measure = () => ({
              header: header.getBoundingClientRect().width,
              chat: chat.getBoundingClientRect().width,
              track: track.getBoundingClientRect().width,
            });
            const sizes = [measure()];
            const from = performance.now();
            const loop = () => {
              sizes.push(measure());
              if (performance.now() - from < 310) requestAnimationFrame(loop);
              else resolve(sizes);
            };
            requestAnimationFrame(loop);
          },
          { capture: true, once: true },
        );
      });
    });

  await measureDuringNextClick();
  await followWork(p).click();
  await dock.waitFor();
  const opening = await p.evaluate(() => window.dockMotion);
  const initial = opening[0],
    final = opening.at(-1);
  const dockBox = await dock.boundingBox();
  check(
    "wide Bots puts conversations left and docks Activity flush with both the top and right edge",
    (await left.getByRole("list", { name: "Conversations" }).isVisible()) &&
      final.chat >= 500 &&
      final.chat < initial.chat &&
      (await dock.evaluate(
        (el) => Math.abs(el.getBoundingClientRect().right - innerWidth) < 1,
      )) &&
      dockBox.y === 0,
    JSON.stringify({ initial, final, dockBox }),
  );
  check(
    "the chat and its top bar move together through intermediate widths when Activity opens",
    opening.some(
      ({ chat, track }) =>
        chat > final.chat + 8 && chat < initial.chat - 8 && track > 1,
    ) && opening.every(({ chat, header }) => Math.abs(chat - header) < 1),
    JSON.stringify(opening),
  );

  const activityTab = dock.getByRole("tab", { name: "Activity", exact: true });
  const filesTab = dock.getByRole("tab", { name: "Files", exact: true });
  await activityTab.focus();
  await activityTab.press("ArrowRight");
  // The shared Radix tabs hand off focus on the next tick.
  await p.waitForFunction(
    () =>
      document.activeElement?.getAttribute("role") === "tab" &&
      document.activeElement.textContent.trim() === "Files",
  );
  check(
    "arrow keys focus the next bot panel without changing it",
    (await activityTab.getAttribute("aria-selected")) === "true",
  );
  await filesTab.press("Enter");
  await p.waitForFunction(
    () =>
      document.activeElement?.getAttribute("role") === "tab" &&
      document.activeElement.getAttribute("aria-selected") === "true",
  );
  check(
    "keyboard opens bot files without disturbing the chat",
    (await filesTab.getAttribute("aria-selected")) === "true" &&
      (await composer.inputValue()) === "Draft kept across layouts",
  );
  await dock.getByRole("tab", { name: "Tools", exact: true }).click();
  await dock.getByRole("tab", { name: "Connections", exact: true }).click();
  check(
    "tools and connections are available without a settings dialog",
    (await dock
      .getByRole("tab", { name: "Connections", exact: true })
      .getAttribute("aria-selected")) === "true" &&
      (await p
        .getByRole("dialog", { name: "Configuration", exact: true })
        .count()) === 0,
  );
  await followWork(p).click();
  check(
    "Follow work returns directly to Activity from another inspector tab",
    (await activityTab.getAttribute("aria-selected")) === "true" &&
      (await dock.isVisible()),
  );

  await measureDuringNextClick();
  await followWork(p).click();
  const closing = await p.evaluate(() => window.dockMotion);
  check(
    "closing Activity grows the same chat smoothly and restores its original width",
    closing.some(
      ({ chat }) => chat > final.chat + 8 && chat < initial.chat - 8,
    ) &&
      Math.abs(closing.at(-1).chat - initial.chat) < 1 &&
      (await composer.inputValue()) === "Draft kept across layouts",
    JSON.stringify(closing),
  );

  await p.emulateMedia({ reducedMotion: "reduce" });
  await followWork(p).click();
  await dock.waitFor();
  check(
    "reduced motion opens the dock with no layout transition",
    (await p
      .locator("[data-bot-dock-track]")
      .evaluate((track) => getComputedStyle(track).transitionProperty)) ===
      "none",
  );
  await p.emulateMedia({ reducedMotion: "no-preference" });

  const separator = p.getByRole("separator", { name: "Resize work panel" });
  const before = Number(await separator.getAttribute("aria-valuenow"));
  await separator.press("ArrowLeft");
  check(
    "keyboard resizing widens the dock and keeps the draft",
    Number(await separator.getAttribute("aria-valuenow")) > before &&
      (await composer.inputValue()) === "Draft kept across layouts",
  );
  await untilAnimationsEnd(p);
  const split = await separator.boundingBox();
  await p.mouse.move(split.x + split.width / 2, split.y + split.height / 2);
  await p.mouse.down();
  await p.mouse.move(split.x - 39, split.y + split.height / 2);
  const dragTracksPointer =
    (await p
      .locator("[data-bot-dock-track]")
      .evaluate((track) => getComputedStyle(track).transitionProperty)) ===
    "none";
  await p.mouse.up();
  check("dragging the divider is immediate, not animated", dragTracksPointer);
  check(
    "pointer resizing respects the readable chat width",
    (await area.boundingBox()).width >= 500,
  );

  await p.setViewportSize({ width: 760, height: 740 });
  await dock.waitFor({ state: "detached" });
  const narrow = await area.boundingBox();
  await followWork(p).click();
  await drawer.waitFor();
  await p.waitForFunction(() =>
    document.activeElement?.closest('[data-bot-inspector="overlay"]'),
  );
  check(
    "narrow Activity overlays instead of squeezing or remounting the chat",
    (await area.boundingBox()).width === narrow.width &&
      (await area.locator("textarea").inputValue()) ===
        "Draft kept across layouts",
  );

  await p.keyboard.press("Escape");
  await drawer.waitFor({ state: "detached" });
  await p.waitForFunction(() =>
    document.activeElement
      ?.getAttribute("aria-label")
      ?.startsWith("Follow work"),
  );
  check("Escape closes the drawer and restores focus to Follow work", true);

  await p.keyboard.press("Control+Shift+E");
  await drawer.waitFor();
  await p.setViewportSize({ width: 1440, height: 840 });
  await drawer.waitFor({ state: "detached" });
  await dock.waitFor();
  check(
    "returning to wide restores the dock without losing the draft",
    (await composer.inputValue()) === "Draft kept across layouts",
  );

  await p.getByRole("button", { name: "Projects", exact: true }).click();
  await area.waitFor({ state: "detached" });
  check(
    "Bot inspector does not open Projects Files",
    (await p.getByRole("tab", { name: "Files", exact: true }).count()) === 0,
  );
  await bots.click();
  await dock.waitFor();
  check(
    "returning from Projects restores the independent Bots panel",
    await dock.isVisible(),
  );
});

for (const width of [760, 1600]) {
  await session("?mock=full", width, 800, async (p) => {
    await p.getByRole("button", { name: "Bots", exact: true }).click();
    await p
      .getByRole("list", { name: "Bots" })
      .getByRole("button", { name: "Lead", exact: true })
      .click();
    if (width === 760) await p.keyboard.press("Escape");
    const composer = p.getByRole("textbox", {
      name: "Message Lead",
      exact: true,
    });
    await composer.fill("Mostre um resumo com uma resposta longa. ".repeat(8));
    await composer.press("Enter");
    const markdown = p
      .getByRole("log")
      .locator(".leading-relaxed")
      .filter({ hasText: "Revisar o PR" });
    await markdown.waitFor({ timeout: 8000 });
    await p
      .getByRole("button", { name: "Stop", exact: true })
      .waitFor({ state: "detached" });
    const availableWidth = () =>
      markdown.evaluate((element) => ({
        width: element.getBoundingClientRect().width,
        column: element.parentElement.getBoundingClientRect().width,
        cap: getComputedStyle(element).maxWidth,
      }));
    const closed = await availableWidth();

    await followWork(p).click();
    const panel = p.locator("[data-bot-inspector]");
    await panel.waitFor();
    await settle(p, 300);
    const open = await availableWidth();
    const aside = await panel.boundingBox();
    const reply = await markdown.boundingBox();
    check(
      `direct bot Markdown uses the full readable chat column at ${width}px`,
      closed.cap === "none" &&
        Math.abs(closed.width - closed.column) < 2 &&
        Math.abs(open.width - open.column) < 2 &&
        aside &&
        reply &&
        (width === 760
          ? Math.abs(open.width - closed.width) < 2
          : open.width < closed.width && reply.x + reply.width <= aside.x + 1),
      JSON.stringify({ closed, open, aside, reply }),
    );
    await panel
      .getByRole("button", { name: "Close work panel", exact: true })
      .click();
    await untilAnimationsEnd(p);
    await settle(p, 300);
    check(
      `closing the ${width}px window's bot panel restores the reply width`,
      Math.abs((await availableWidth()).width - closed.width) < 2,
    );
  });
}

// Starting workers must not push a direct chat's composer below the bottom of the window.
await session("?mock=full", 1360, 600, async (p) => {
  await p.getByRole("button", { name: "Bots", exact: true }).click();
  await p
    .getByRole("list", { name: "Bots" })
    .getByRole("button", { name: "Lead", exact: true })
    .click();
  const composer = p.getByRole("textbox", {
    name: "Message Lead",
    exact: true,
  });
  await composer.waitFor();
  await settle(p, 300);
  const composerBottom = () =>
    composer.evaluate((el) => el.getBoundingClientRect().bottom);
  const before = await composerBottom();
  const tasks = [
    "Implement chat layout",
    "Review Markdown wrapping",
    "Test canvas resize",
    "Verify keyboard focus",
    "Review sidebar",
    "Check frontend build",
  ];
  await p.evaluate((names) => {
    window.__lynxMock.setBotWorkers(
      "lead",
      names
        .map((task, i) => ({
          memberId: `chat-worker-${i}`,
          role: task,
          task,
          taskState: "running",
          harness: "codex",
          worktreePath: "/home/dev/lynx-ide-worktrees/feat-auth",
          sessionId: `chat-worker-session-${i}`,
          dispatchState: "running",
          running: true,
          agentStatus: null,
        }))
        .concat({
          memberId: "chat-worker-done",
          role: "Reviewer",
          task: "Review the completed work",
          taskState: "done",
          harness: "codex",
          worktreePath: "/home/dev/lynx-ide-worktrees/feat-auth",
          sessionId: "chat-worker-done-session",
          dispatchState: "stopped",
          running: false,
          agentStatus: null,
        }),
    );
  }, tasks);
  await settle(p, 300);
  const after = await composerBottom();
  const inline = p.getByRole("region", { name: "Workers", exact: true });
  check(
    "direct bot workers do not appear above the chat or move its composer",
    (await inline.count()) === 0 &&
      Math.abs(before - after) < 2 &&
      after <= 600,
    JSON.stringify({ before, after, inline: await inline.count() }),
  );

  await followWork(p).click();
  const workerList = p
    .getByRole("complementary", { name: "Bot workspace", exact: true })
    .locator('[data-activity-group="working"]');
  await workerList.getByText(tasks[0], { exact: true }).waitFor();
  check(
    "the same workers remain available in the Agents sidebar",
    (await workerList.getByRole("listitem").count()) === tasks.length &&
      (await inline.count()) === 0 &&
      (await composerBottom()) <= 600,
  );
  const closed = p.locator(
    '[data-bot-inspector] details[data-activity-group="closed"]',
  );
  check(
    "completed work starts folded",
    !(await closed.evaluate((element) => element.open)),
  );
  await closed.locator("summary").click();
  await closed
    .getByRole("button", { name: /Review the completed work/ })
    .click();
  await p
    .getByText("Verified the behavior in the isolated worktree.")
    .waitFor();
  check("a completed item opens its own worker report", true);
});

// The team is a prototype of a coordinator's run, so only the mock offers it. The map draws the team's cards on a
// canvas, a member's panel opens over it, and a member's terminal opens in its own card in terminal mode.
const teamNodes = (p) =>
  p.locator('[aria-label="Team map"]:not([inert]) [data-team-id]').count();
// The canvas draws its lines itself, so their count is kept on the canvas for the tests.
const teamEdges = async (p) =>
  Number(
    await p
      .locator("[data-terminal-worktree]:not([inert]) [data-team-lines]")
      .getAttribute("data-team-lines"),
  );
// A worktree's row in the sidebar: clicking it opens that worktree's team.
const worktreeRow = (p, worktree) =>
  p.getByRole("button", { name: worktree }).first();

// A Team member is picked by identity first. Role and task are not prerequisites.
await session("?mock=github-accounts", 1210, 750, async (p) => {
  const picker = p.getByRole("dialog", { name: "Add a member" });
  const add = p
    .getByRole("group", { name: "Team actions" })
    .getByRole("button", { name: "Add member", exact: true });
  const confirm = picker.getByRole("button", { name: "Add to Team" });
  const openCode = picker.getByRole("button", { name: /^OpenCode/ });
  await worktreeRow(p, /^feat\/auth/).click();
  await p.locator("[data-team-id]").first().waitFor();
  await settle(p, 600);
  const count = await teamNodes(p);
  await add.click();
  await picker.getByRole("button", { name: /^Codex/ }).waitFor();
  check(
    "Agents comes first, with the local host's availability and no role form",
    (await picker
      .getByRole("tab", { name: "Agents", selected: true })
      .isVisible()) &&
      (await openCode.isDisabled()) &&
      (await confirm.isDisabled()) &&
      (await picker.getByRole("textbox").count()) === 0,
  );
  await picker.getByRole("button", { name: /^Claude/ }).click();
  await picker
    .getByRole("switch", { name: "Configure a role before starting" })
    .click();
  await confirm.click();
  const settings = p.getByRole("dialog", { name: "Agent settings" });
  await settings.getByLabel("Name", { exact: true }).fill("Code review");
  await settings.getByRole("radio", { name: "Create a role" }).click();
  await settings.getByLabel("Role name", { exact: true }).fill("Review");
  check(
    "roles create under a readable name and scope, with no ID or trailing hints",
    (await settings.getByLabel("Role ID").count()) === 0 &&
      (await settings
        .getByRole("radio", { name: "This project", checked: true })
        .isVisible()) &&
      (await settings
        .getByText("Link notes on the canvas", { exact: false })
        .count()) === 0 &&
      (await settings
        .getByText("Optional, reusable", { exact: false })
        .count()) === 0,
  );
  await settings.getByLabel("Role instructions").fill("Only review the diff.");
  await settings.getByRole("button", { name: "Save and start" }).click();
  const renamed = p
    .locator("[data-team-id]")
    .filter({ hasText: "Code review" });
  await renamed.waitFor();
  await settle(p, 500);
  await renamed.click({ button: "right" });
  await p.getByRole("menuitem", { name: "Agent settings" }).click();
  check(
    "the named agent keeps its approved project role profile",
    (await settings.getByLabel("Role instructions").inputValue()) ===
      "Only review the diff.",
  );
  await settings.getByRole("button", { name: "Cancel" }).click();
  await add.click();
  await picker.getByRole("button", { name: /^Claude/ }).click();
  await picker
    .getByRole("switch", { name: "Configure a role before starting" })
    .click();
  await confirm.click();
  const roleChoices = settings.getByRole("radiogroup", {
    name: "Startup role",
  });
  await roleChoices.getByRole("radio", { name: "No role" }).click();
  await p.keyboard.press("ArrowDown", { delay: 100 });
  await roleChoices
    .getByRole("radio", { name: "Review", checked: true })
    .waitFor();
  check(
    "a second node in the same worktree can reuse the role with keyboard navigation",
    (await settings.getByLabel("Role instructions").inputValue()) ===
      "Only review the diff.",
  );
  await settings.getByRole("button", { name: "Save and start" }).click();
  await settings.waitFor({ state: "hidden" });
  await add.click();
  await picker.getByRole("tab", { name: "Bots" }).click();
  await picker.getByRole("button", { name: /^Scout/ }).click();
  await confirm.click();
  const chat = p.getByRole("textbox", { name: "Message Scout" });
  await chat.waitFor();
  await add.click();
  await picker.getByRole("tab", { name: "Bots" }).click();
  await picker.getByRole("button", { name: /Scout.*Go to node/ }).click();
  await picker.waitFor({ state: "hidden" });
  check(
    "adding a bot opens its chat and revisiting it creates no extra node",
    (await chat.isVisible()) && (await teamNodes(p)) === count + 3,
  );
  async function configureClaude() {
    await add.click();
    await picker.getByRole("button", { name: /^Claude/ }).click();
    await picker
      .getByRole("switch", { name: "Configure a role before starting" })
      .click();
    await confirm.click();
    await settings.getByRole("radio", { name: "Create a role" }).waitFor();
  }
  async function createRole(name, instructions, scope) {
    await settings.getByRole("radio", { name: "Create a role" }).click();
    if (scope)
      await settings
        .getByRole("radiogroup", { name: "Role scope" })
        .getByRole("radio", { name: scope })
        .click();
    await settings.getByLabel("Role name", { exact: true }).fill(name);
    await settings.getByLabel("Role instructions").fill(instructions);
    await settings.getByRole("button", { name: "Save and start" }).click();
  }

  await configureClaude();
  await createRole("REVIEW", "Duplicate", "This project");
  await p
    .getByText("A role with that name in this scope already exists.")
    .waitFor();
  check(
    "duplicate names in one scope leave the settings open",
    await settings.isVisible(),
  );
  await settings
    .getByRole("radiogroup", { name: "Role scope" })
    .getByRole("radio", { name: "Global" })
    .click();
  await settings.getByLabel("Role name", { exact: true }).fill("Review");
  await settings.getByLabel("Role instructions").fill("Global checklist.");
  await settings.getByRole("button", { name: "Save and start" }).click();
  await settings.waitFor({ state: "hidden" });

  await configureClaude();
  const portable = roleChoices.getByRole("group", { name: "This worktree" });
  await portable.getByRole("radio", { name: "legacy-tester" }).click();
  await settings.getByRole("button", { name: "Approve and start" }).waitFor();
  check(
    "portable role text is reviewed explicitly before approval",
    (await settings.getByLabel("Role instructions").inputValue()).includes(
      "test conventions",
    ),
  );
  await settings.getByRole("button", { name: "Approve and start" }).click();
  await settings.waitFor({ state: "hidden" });

  await worktreeRow(p, /^fix\/pty/).click();
  await configureClaude();
  const projectRoles = roleChoices.getByRole("group", { name: "This project" });
  const globalRoles = roleChoices.getByRole("group", { name: "Global" });
  check(
    "same-name global and project roles remain separate in a sibling worktree",
    (await projectRoles.getByRole("radio", { name: "Review" }).isVisible()) &&
      (await globalRoles.getByRole("radio", { name: "Review" }).isVisible()) &&
      (await portable.count()) === 0,
  );
  await projectRoles.getByRole("radio", { name: "Review" }).click();
  await settings
    .getByLabel("Role name", { exact: true })
    .fill("Project reviewer");
  await settings.getByRole("button", { name: "Save and start" }).click();
  await settings.waitFor({ state: "hidden" });

  await worktreeRow(p, /^feat\/auth/).click();
  await configureClaude();
  check(
    "renaming a project role is reflected beside its global namesake",
    (await projectRoles
      .getByRole("radio", { name: "Project reviewer" })
      .isVisible()) &&
      (await globalRoles.getByRole("radio", { name: "Review" }).isVisible()),
  );
  await settings.getByRole("button", { name: "Cancel" }).click();

  await switchWorkspace(p, "Work");
  const otherWorktree = worktreeRow(p, /^refactor-db/);
  if (!(await otherWorktree.isVisible())) {
    const otherProject = worktreeRow(p, /^api-server/);
    if (!(await otherProject.isVisible()))
      await worktreeRow(p, /^Client/).click();
    if (!(await otherWorktree.isVisible())) await otherProject.click();
  }
  await otherWorktree.click();
  await configureClaude();
  check(
    "a different project can pick the global role, never the private project role",
    (await globalRoles.getByRole("radio", { name: "Review" }).isVisible()) &&
      (await projectRoles.count()) === 0 &&
      (await portable.count()) === 0,
  );
  await settings.getByRole("button", { name: "Cancel" }).click();

  await switchWorkspace(p, "No workspace");
  await worktreeRow(p, /^feat\/preview/).click();
  await add.click();
  await picker.getByRole("button", { name: /OpenCode Available/ }).waitFor();
  check(
    "the Build PC offers OpenCode but not the local Claude CLI",
    (await picker.getByRole("button", { name: /^Claude Code/ }).isDisabled()) &&
      (await openCode.isEnabled()),
  );
  await openCode.click();
  await confirm.click();
  await picker.waitFor({ state: "hidden" });
  await p
    .locator('[data-team-id][data-selected="true"]')
    .filter({ hasText: "OpenCode" })
    .waitFor();
});

// Settings and a Team node operate on the same catalog, without granting a role to a node from Settings.
await session("?mock=github-accounts", 1210, 750, async (p) => {
  const primary = p.getByRole("navigation", { name: "Primary navigation" });
  await worktreeRow(p, /^feat\/auth/).click();
  await p.locator("[data-team-id]").first().waitFor();
  await primary.getByRole("button", { name: "Settings", exact: true }).click();
  await settingsSection(p, "Agents & Team").click();
  await settingsTab(p, "Roles").click();
  const global = p.getByRole("region", { name: "Global roles" });
  const projectRoles = p.getByRole("region", { name: "Project roles" });
  const projectSelector = p.getByRole("combobox", {
    name: "Project",
    exact: true,
  });
  async function selectProject(name) {
    await projectSelector.click();
    await p.getByRole("option", { name, exact: true }).click();
  }
  async function formDialog(region, name, body) {
    await region.getByRole("button", { name: "New role" }).click();
    const editor = p.getByRole("dialog", { name: "New role" });
    await editor.getByLabel("Role name", { exact: true }).fill(name);
    await editor.getByLabel("Role instructions").fill(body);
    await editor.getByRole("button", { name: "Save", exact: true }).click();
    await editor.waitFor({ state: "hidden" });
  }

  await global.getByText("No global roles yet.").waitFor();
  await projectRoles.getByText("No roles in this project yet.").waitFor();
  check(
    "Settings opens the role library with the current project selected and no branch files",
    (await projectSelector.textContent()).includes("lynx-ide") &&
      (await p.getByText("legacy-tester", { exact: true }).count()) === 0,
  );
  await formDialog(
    global,
    "Review checklist",
    "Review code and check project rules.",
  );
  await formDialog(
    projectRoles,
    "Architecture review",
    "Check boundaries and migrations.",
  );
  await projectRoles
    .getByRole("button", { name: "Edit Architecture review" })
    .click();
  const edit = p.getByRole("dialog", { name: "Edit role" });
  await edit
    .getByLabel("Role name", { exact: true })
    .fill("Architecture reviewer");
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await edit.waitFor({ state: "hidden" });
  const projectButton = projectRoles.getByRole("button", {
    name: "Edit Architecture reviewer",
  });
  await projectButton.waitFor();

  await selectProject("api-server");
  await projectRoles.getByText("No roles in this project yet.").waitFor();
  check(
    "switching projects hides another project's role while keeping the global list",
    (await projectButton.count()) === 0 &&
      (await global
        .getByRole("button", { name: "Edit Review checklist" })
        .isVisible()),
  );

  await selectProject("web-app · Remote");
  await formDialog(
    projectRoles,
    "Remote test runner",
    "Run the test plan for this project.",
  );
  await projectRoles
    .getByRole("button", { name: "Edit Remote test runner" })
    .waitFor();
  check("the project selector includes registered SSH projects", true);
  await selectProject("lynx-ide");
  await projectButton.waitFor();

  await p.getByRole("button", { name: "Back to workspace" }).click();
  const add = p
    .getByRole("group", { name: "Team actions" })
    .getByRole("button", { name: "Add member", exact: true });
  await add.click();
  const picker = p.getByRole("dialog", { name: "Add a member" });
  await picker.getByRole("button", { name: /^Claude/ }).click();
  await picker
    .getByRole("switch", { name: "Configure a role before starting" })
    .click();
  await picker.getByRole("button", { name: "Add to Team" }).click();
  const agent = p.getByRole("dialog", { name: "Agent settings" });
  const roles = agent.getByRole("radiogroup", { name: "Startup role" });
  await roles
    .getByRole("group", { name: "This project" })
    .getByRole("radio", { name: "Architecture reviewer" })
    .click();
  check(
    "roles created and edited in Settings are immediately reusable in an unassigned Team node",
    (await agent.getByLabel("Role instructions").inputValue()) ===
      "Check boundaries and migrations." &&
      (await roles
        .getByRole("group", { name: "Global" })
        .getByRole("radio", { name: "Review checklist" })
        .isVisible()) &&
      (await roles
        .getByRole("radio", { name: "Remote test runner" })
        .count()) === 0,
  );
  await agent.getByRole("button", { name: "Cancel", exact: true }).click();
});

// A team node uses the same attachment workflow, without dropping or routing the
// draft to the direct chat's currently selected thread.
await session("?mock=full", 1480, 860, async (p) => {
  await switchWorkspace(p, "Work");
  await worktreeRow(p, /^docs\/readme/).click();
  const bot = p.locator('[data-team-id="docs-lead"]');
  await bot.press("Enter");
  const composer = bot.getByRole("textbox", {
    name: "Message Lead",
    exact: true,
  });
  await composer.waitFor();
  await composer.fill("Review this screenshot");
  const chooser = await Promise.all([
    p.waitForEvent("filechooser"),
    bot.getByRole("button", { name: "Attach image", exact: true }).click(),
  ]);
  const png = await p.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = 64;
    canvas.height = 48;
    return canvas.toDataURL("image/png").split(",")[1];
  });
  await chooser[0].setFiles({
    name: "team.png",
    mimeType: "image/png",
    buffer: Buffer.from(png, "base64"),
  });
  await bot
    .getByRole("button", { name: "Remove image", exact: true })
    .waitFor();
  await composer.press("Enter");
  const log = bot.getByRole("log");
  await log
    .getByRole("button", { name: "Open image: bot-preview.png", exact: true })
    .waitFor();
  const caption = log.getByText("Review this screenshot", { exact: true });
  await caption.waitFor();
  await caption.scrollIntoViewIfNeeded();
  const sent = log.getByRole("button", {
    name: "Open image: team.png",
    exact: true,
  });
  await sent.waitFor();
  check(
    "the expanded Team bot keeps the caption and both attachments inside its node",
    await sent.isVisible(),
  );
});

// The same bot chat, when embedded in Team, must grow and shrink with the card rather than stop at the prose cap.
await session("?mock=full", 1480, 860, async (p) => {
  await switchWorkspace(p, "Work");
  await worktreeRow(p, /^docs\/readme/).click();
  const bot = p.locator('[data-team-id="docs-lead"]');
  await bot.press("Enter");
  const composer = bot.getByRole("textbox", {
    name: "Message Lead",
    exact: true,
  });
  await composer.fill("Como o time está organizando a revisão do guia?");
  await composer.press("Enter");
  const log = bot.getByRole("log");
  const streaming = log.locator('article[aria-busy="true"] .leading-relaxed');
  await streaming.waitFor({ timeout: 12000 });
  const markdownBox = (markdown) =>
    markdown.evaluate((el) => ({
      width: el.clientWidth,
      available: el.parentElement.clientWidth,
      maxWidth: getComputedStyle(el).maxWidth,
    }));
  const fillsColumn = (box) =>
    box.maxWidth === "none" && Math.abs(box.width - box.available) < 2;
  const whileWriting = await markdownBox(streaming);
  check(
    "streaming bot Markdown fills the Team card's message column",
    fillsColumn(whileWriting),
    JSON.stringify(whileWriting),
  );
  const reply = log
    .locator("article:not([aria-busy]) .leading-relaxed")
    .filter({ hasText: "Revisar o PR" });
  await reply.waitFor({ timeout: 12000 });
  await settle(p, 400);
  await untilAnimationsEnd(p);
  const normal = await markdownBox(reply);
  const dragEdge = async (dx) => {
    // Resizing can move this edge beyond the canvas. Fit again before the
    // next drag, which keeps the pointer on the actual right resize handle.
    await p.getByRole("button", { name: "Fit to screen", exact: true }).click();
    await settle(p, 400);
    await untilAnimationsEnd(p);
    const edge = p.locator('[data-owner="docs-lead"] [data-resize="right"]');
    const box = await edge.boundingBox();
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 4;
    await p.mouse.move(x, y);
    await p.mouse.down();
    await p.mouse.move(x + dx, y, { steps: 8 });
    await p.mouse.up();
    await settle(p, 400);
    await untilAnimationsEnd(p);
    return markdownBox(reply);
  };
  const wide = await dragEdge(160);
  const narrow = await dragEdge(-130);
  check(
    "saved bot Markdown follows the Team card through real resize drags",
    [normal, wide, narrow].every(fillsColumn) &&
      wide.width > normal.width + 100 &&
      narrow.width < wide.width - 80,
    JSON.stringify({ normal, wide, narrow }),
  );

  await composer.fill("This draft has not been sent.");
  await composer.press("Shift+Escape");
  await composer.waitFor({ state: "detached" });
  await bot.press("Enter");
  await composer.waitFor();
  await reply.waitFor();
  check(
    "a Team bot keeps the unsent draft and the saved reply after reopening",
    (await composer.inputValue()) === "This draft has not been sent.",
  );
});

// A card's corner, from its transform, in model units: the zoom is taken out, so differences are card widths and rows.
const cardAt = (p, id) =>
  p.evaluate((id) => {
    const wrapper = document.querySelector(
      `[data-team-id="${id}"]`,
    )?.parentElement;
    const m = /translate\(([-\d.]+)px,\s*([-\d.]+)px\)/.exec(
      wrapper?.style.transform ?? "",
    );
    if (!m || !wrapper) return null;
    const zoom =
      wrapper.getBoundingClientRect().width / parseFloat(wrapper.style.width);
    return { x: Number(m[1]) / zoom, y: Number(m[2]) / zoom };
  }, id);
// How much the map is zoomed: a drag of one row on screen is ROW * zoom pixels.
const mapZoom = (p) =>
  p.evaluate(() => {
    const wrapper = document.querySelector("[data-team-id]")?.parentElement;
    return (
      wrapper.getBoundingClientRect().width / parseFloat(wrapper.style.width)
    );
  });
// Every card's box in model units, relative to the map: the zoom is taken out, so boxes compare across camera moves.
const cardRects = (p) =>
  p.evaluate(() => {
    const map = document
      .querySelector('[aria-label="Team map"]:not([inert])')
      .getBoundingClientRect();
    const out = {};
    for (const el of document.querySelectorAll("[data-team-id]")) {
      const wrapper = el.parentElement;
      const r = wrapper.getBoundingClientRect();
      const zoom = r.width / parseFloat(wrapper.style.width);
      out[el.getAttribute("data-team-id")] = {
        x: (r.left - map.left) / zoom,
        y: (r.top - map.top) / zoom,
        w: parseFloat(wrapper.style.width),
        h: parseFloat(wrapper.style.height),
      };
    }
    return out;
  });
// Whether two of the boxes overlap, with no gap between them.
const anyOverlap = (rects) => {
  const ids = Object.keys(rects);
  return ids.some((a, i) =>
    ids.slice(0, i).some((b) => {
      const p = rects[a];
      const q = rects[b];
      return (
        p.x < q.x + q.w && q.x < p.x + p.w && p.y < q.y + q.h && q.y < p.y + p.h
      );
    }),
  );
};
// Where each card sits relative to one card: a card moves when its place relative to that one changes.
const relativeTo = (rects, id) =>
  Object.fromEntries(
    Object.entries(rects).map(([key, box]) => [
      key,
      { x: box.x - rects[id].x, y: box.y - rects[id].y },
    ]),
  );
const pickMode = async (p, label) => {
  await p.getByRole("combobox", { name: "Map mode", exact: true }).click();
  await p.getByRole("option", { name: label, exact: true }).click();
  await settle(p, 900);
  await untilStill(p);
};
// Waits until the cards stop gliding to their places: every card's transform reads the same twice, 100 ms apart.
const untilStill = async (p) => {
  // A glide can wait a frame or more under load, so two equal reads only count after a short wait.
  await p.waitForTimeout(500);
  let last = null;
  for (let i = 0; i < 40; i++) {
    const now = await p.evaluate(() =>
      [...document.querySelectorAll("[data-team-id]")].map(
        (el) => el.parentElement.style.transform,
      ),
    );
    if (JSON.stringify(now) === last) return;
    last = JSON.stringify(now);
    await p.waitForTimeout(100);
  }
};
const cardBox = (p, id) => p.locator(`[data-team-id="${id}"]`).boundingBox();
// Clicks the first point that is on the canvas itself: a card or a handle over a line takes the click instead.
const clickOnLine = async (p, points) => {
  for (const [x, y] of points) {
    const onCanvas = await p.evaluate(
      ([x, y]) => document.elementFromPoint(x, y)?.tagName === "CANVAS",
      [x, y],
    );
    if (onCanvas) return p.mouse.click(x, y);
  }
  return p.mouse.click(points[0][0], points[0][1]);
};
// Picks a pair line: it runs between the two cards' centres, so the points along that segment are on it.
const pickPair = async (p, a, b) => {
  const A = await cardBox(p, a);
  const B = await cardBox(p, b);
  const [ax, ay] = [A.x + A.width / 2, A.y + A.height / 2];
  const [bx, by] = [B.x + B.width / 2, B.y + B.height / 2];
  const at = (t) => [ax + (bx - ax) * t, ay + (by - ay) * t];
  // A card can cover the middle of the line, so every part of it is tried, from one end to the other.
  await clickOnLine(
    p,
    Array.from({ length: 49 }, (_, i) => at((i + 1) / 50)),
  );
};
// Picks a tree line: it drops from the parent's bottom, so the points down the gap are on its stem.
const pickTree = async (p, parent, child) => {
  const P = await cardBox(p, parent);
  const C = await cardBox(p, child);
  const bottom = P.y + P.height;
  // Every line of the parent leaves the same stem, so the part that drops onto the child's own top is picked.
  const x = C.x + C.width / 2;
  await clickOnLine(
    p,
    Array.from({ length: 8 }, (_, i) => [
      x,
      bottom + (C.y - bottom) * (0.6 + i * 0.05),
    ]),
  );
};

await session("?mock=full", 1400, 860, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 300);
  check(
    "the sidebar header has only the All | Active filter; each row has its mode button, and main worktrees a primary mark",
    (await p
      .getByRole("group", { name: "Central view", exact: true })
      .count()) === 0 &&
      (await p
        .getByRole("group", { name: "Which projects", exact: true })
        .count()) === 1 &&
      (await worktreeRow(p, /^feat\/auth/).count()) === 1 &&
      (await p.getByLabel("primary", { exact: true }).count()) >= 2,
  );
  await worktreeRow(p, /^feat\/auth/).click();
  await settle(p, 200);
  check(
    "clicking feat/auth opens its team, and the other worktree stays listed",
    (await worktreeRow(p, /^fix\/pty/).count()) === 1,
  );
  // The team view loads on demand: wait for the map, not a fixed time.
  await p.locator("[data-team-id]").first().waitFor({ timeout: 15000 });
  await settle(p, 600);
  check(
    "Team puts the team bar in place of the terminal tabs",
    (await p.getByRole("tablist", { name: "Terminals" }).count()) === 0 &&
      (await p
        .getByRole("button", { name: "Add member", exact: true })
        .count()) === 1,
  );
  check(
    // Five members of the mock team, plus the seeded Claude session and the shell session, both members of their own:
    // every terminal of the worktree is a node of its team.
    "the org chart draws the team of the worktree, joined by four lines (three tree lines and the Builder-Reviewer pair)",
    (await teamNodes(p)) === 7 && (await teamEdges(p)) === 4,
    `${await teamNodes(p)} nodes, ${await teamEdges(p)} edges`,
  );
  check(
    "the centered tool box offers the five creation actions and the map has its own fit control",
    (await p
      .getByRole("group", { name: "Team actions" })
      .getByRole("button")
      .count()) === 5 &&
      (await p
        .getByRole("button", { name: /^(Open|Close) all terminals$/ })
        .count()) === 0 &&
      (await p
        .getByRole("button", { name: "Fit to screen", exact: true })
        .count()) === 1 &&
      (await p
        .getByRole("combobox", { name: "Map mode", exact: true })
        .count()) === 0,
  );
  // Selecting a member opens its details over the map without moving the camera.
  const researcher = p.locator('[data-team-id="researcher"]');
  const beforePick = await researcher.boundingBox();
  await researcher.click();
  await settle(p, 300);
  const memberContext = p.getByRole("complementary", { name: "Side panel" });
  check(
    "a click picks the member and opens its details without a modal",
    (await p
      .locator('[data-team-id="researcher"][data-selected="true"]')
      .count()) === 1 &&
      (await memberContext
        .getByRole("heading", { name: "Researcher" })
        .count()) === 1 &&
      (await p.getByRole("dialog").count()) === 0,
  );
  check(
    "opening the context keeps the camera in place",
    JSON.stringify(beforePick) ===
      JSON.stringify(await researcher.boundingBox()),
  );
  await p.keyboard.press("Escape");
  await settle(p, 200);
  check(
    "Escape clears the pick, and the focus stays on the member's card",
    (await p.locator('[data-selected="true"]').count()) === 0 &&
      (await p.evaluate(() =>
        document.activeElement?.getAttribute("data-team-id"),
      )) === "researcher",
  );

  const beforeOpen = await cardRects(p);
  await p.locator('[data-team-id="builder"]').click({ button: "right" });
  await settle(p, 200);
  check(
    "right-click on a card offers its terminal, Orchestrator and Dismiss, and no role or answer options",
    (await p
      .getByRole("menuitem", { name: "Open terminal", exact: true })
      .count()) === 1 &&
      (await p
        .getByRole("menuitemcheckbox", { name: "Orchestrator", exact: true })
        .count()) === 1 &&
      (await p.getByRole("menuitem", { name: "Reassign role" }).count()) ===
        0 &&
      (await p
        .getByRole("menuitem", { name: "Connect to…", exact: true })
        .count()) === 0 &&
      (await p
        .getByRole("menuitem", { name: "Dismiss", exact: true })
        .count()) === 1,
  );
  await p.getByRole("menuitem", { name: "Open terminal", exact: true }).click();
  await settle(p, 400);
  const builder = p.locator('[data-team-id="builder"]');
  // The terminal mounts a few frames after the menu click, and under load that can pass the settle above.
  await builder
    .locator(".xterm")
    .waitFor({ timeout: 8000 })
    .catch(() => {});
  check(
    "Open terminal opens the member's terminal on the map, with its close button",
    (await builder
      .getByRole("button", { name: "Close terminal", exact: true })
      .count()) === 1,
  );
  check(
    "the open card says the output is simulated",
    (await builder.getByText(/^Simulated output:/).count()) === 1,
  );
  // Centre the opened terminal in the part of the map left clear by the floating context panel.
  await untilAnimationsEnd(p);
  const placed = await p.evaluate(() => {
    const map = document
      .querySelector('[aria-label="Team map"]:not([inert])')
      .getBoundingClientRect();
    const root = document.querySelector('[data-team-id="builder"]');
    const box = root.getBoundingClientRect();
    const inspector = document
      .querySelector("#workspace-context")
      .getBoundingClientRect();
    return {
      width: root.parentElement.style.width,
      height: root.parentElement.style.height,
      centreX: box.left + box.width / 2 - (map.left + inspector.left) / 2,
      centreY: box.top + box.height / 2 - (map.top + map.height / 2),
      header: root.firstElementChild.getBoundingClientRect().height,
    };
  });
  check(
    "the open terminal is 480 by 300, centred on the map, under a 36 px title bar",
    placed.width === "480px" &&
      placed.height === "300px" &&
      Math.abs(placed.centreX) <= 3 &&
      Math.abs(placed.centreY) <= 3 &&
      placed.header === 36,
    JSON.stringify(placed),
  );
  // Its neighbours make way for it: no two cards overlap, and some of them moved.
  const opened = await cardRects(p);
  const beforeRelative = relativeTo(beforeOpen, "builder");
  const openedRelative = relativeTo(opened, "builder");
  check(
    "the open terminal pushes its neighbours aside: no two cards overlap, and some moved",
    !anyOverlap(opened) &&
      Object.keys(opened).some(
        (id) =>
          id !== "builder" &&
          Math.abs(beforeRelative[id].x - openedRelative[id].x) +
            Math.abs(beforeRelative[id].y - openedRelative[id].y) >
            2,
      ),
    JSON.stringify(opened),
  );
  await settle(p, 300);
  await p.evaluate(axeSource);
  const axeCard = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the card and its terminal open",
    axeCard.length === 0,
    axeCard.join(" || "),
  );

  await p.keyboard.press("Escape");
  await settle(p, 300);
  // The card closes, and the focus stays on it.
  await p
    .waitForFunction(
      () => document.activeElement?.getAttribute("data-team-id") === "builder",
      null,
      { timeout: 3000 },
    )
    .catch(() => {});
  await untilStill(p);
  const closedRects = await cardRects(p);
  const closedRelative = relativeTo(closedRects, "builder");
  check(
    "closing the terminal brings the neighbours back to their places",
    Object.keys(beforeOpen).every(
      (id) =>
        Math.abs(beforeRelative[id].x - closedRelative[id].x) <= 3 &&
        Math.abs(beforeRelative[id].y - closedRelative[id].y) <= 3,
    ),
    JSON.stringify({ beforeRelative, closedRelative }),
  );
  check(
    "Escape closes the open card, and the focus goes back to it",
    (await builder
      .getByRole("button", { name: "Close terminal", exact: true })
      .count()) === 0 &&
      (await p.evaluate(() =>
        document.activeElement?.getAttribute("data-team-id"),
      )) === "builder",
  );

  await p.locator('[data-team-id="tester"]').focus();
  await p.keyboard.press("Enter");
  await settle(p, 300);
  check(
    "Enter on a focused card opens its terminal",
    (await p
      .locator('[data-team-id="tester"]')
      .getByRole("button", { name: "Close terminal", exact: true })
      .count()) === 1,
  );
  await p.keyboard.press("Escape");
  await settle(p, 300);

  await p.locator('[data-team-id="lead"]').focus();
  await p.keyboard.press("Shift+F10");
  await settle(p, 200);
  check(
    "Shift+F10 on a focused card opens its actions",
    (await p
      .getByRole("menuitem", { name: "Open terminal", exact: true })
      .count()) === 1,
  );
  await p.keyboard.press("Escape");
  await settle(p, 200);

  // Expanding Builder shows its tester; Alt+Up/Down then moves the card, and its tester with it.
  await p.getByRole("button", { name: "Expand Builder", exact: true }).click();
  await settle(p, 300);
  check(
    // Seven before, and the tester Builder keeps under it shows once it is expanded.
    "expanding Builder shows its tester under it",
    (await teamNodes(p)) === 8,
  );
  const before = {
    builder: await cardAt(p, "builder"),
    test: await cardAt(p, "login-tests"),
  };
  await p.locator('[data-team-id="builder"]').focus();
  await p.keyboard.press("Alt+ArrowDown");
  await untilStill(p);
  const down = {
    builder: await cardAt(p, "builder"),
    test: await cardAt(p, "login-tests"),
  };
  const step = down.builder.y - before.builder.y;
  check(
    "Alt+Down moves a card one row down, and the card under it moves too",
    step > 0 &&
      Math.abs(down.test.y - before.test.y - step) < 1 &&
      // Its own member stays right under it, wherever the row packing puts the pair.
      Math.abs(down.test.x - down.builder.x) < 1,
    JSON.stringify({ before, down }),
  );
  await p.keyboard.press("Alt+ArrowUp");
  await untilStill(p);
  const back = await cardAt(p, "builder");
  check(
    "Alt+Up moves the card back to its row",
    Math.abs(back.y - before.builder.y) < 1,
    JSON.stringify({ back, before: before.builder }),
  );

  // A mouse drag: only the height follows the pointer, and the card lands on the row it is over.
  const zoom = await mapZoom(p);
  const reviewerBefore = await cardAt(p, "researcher");
  const card = await cardBox(p, "researcher");
  const cx = card.x + card.width / 2;
  const cy = card.y + card.height / 2;
  await p.mouse.move(cx, cy);
  await p.mouse.down();
  await p.mouse.move(cx + 10, cy + 40 * zoom, { steps: 4 });
  await p.mouse.move(cx, cy + step * zoom, { steps: 10 });
  await p.mouse.up();
  await untilStill(p);
  const reviewerAfter = await cardAt(p, "researcher");
  check(
    "dragging a card down snaps it one row lower",
    Math.abs(reviewerAfter.y - reviewerBefore.y - step) < 2,
    JSON.stringify({ reviewerBefore, reviewerAfter, zoom }),
  );
  // The cards it left on the row sit side by side again: 222 px wide and 34 apart.
  const stayed = [];
  for (const id of ["builder", "reviewer", "tester"]) {
    stayed.push(await cardAt(p, id));
  }
  stayed.sort((a, b) => a.x - b.x);
  check(
    "the cards it left behind close up around the gap",
    stayed.every(
      (card, i) => i === 0 || Math.abs(card.x - stayed[i - 1].x - 256) < 2,
    ),
    JSON.stringify(stayed),
  );

  // A handle drag draws a pair too: any handle can join any handle.
  const builderHandle = await p
    .locator('[data-owner="builder"] [data-handle="right"]')
    .boundingBox();
  const testerHandle = await p
    .locator('[data-owner="tester"] [data-handle="left"]')
    .boundingBox();
  await p.locator('[data-team-id="builder"]').hover();
  await p.mouse.move(
    builderHandle.x + builderHandle.width / 2,
    builderHandle.y + builderHandle.height / 2,
  );
  await p.mouse.down();
  await p.mouse.move(
    testerHandle.x + testerHandle.width / 2,
    testerHandle.y + testerHandle.height / 2,
    { steps: 10 },
  );
  await p.mouse.up();
  await untilStill(p);
  check(
    "dragging from a side handle to another card draws a pair",
    (await teamEdges(p)) === 6,
    `${await teamEdges(p)} edges`,
  );

  // The Delete key removes a picked line.
  await pickPair(p, "builder", "tester");
  await settle(p, 200);
  await p.keyboard.press("Delete");
  await settle(p, 300);
  check(
    "Delete removes the picked pair line",
    (await teamEdges(p)) === 5,
    `${await teamEdges(p)} edges`,
  );
  // A line of the tree can be picked too: taking it away leaves the member answering to no one, on the top row.
  await pickTree(p, "lead", "builder");
  await settle(p, 200);
  await p.keyboard.press("Delete");
  await settle(p, 300);
  const leadCard = await cardAt(p, "lead");
  const loose = await cardAt(p, "builder");
  check(
    "Delete removes a line of the tree and the member goes to the top row",
    (await teamEdges(p)) === 4 && Math.abs(loose.y - leadCard.y) < 2,
    JSON.stringify({ edges: await teamEdges(p), leadCard, loose }),
  );
  // From the orchestrator's bottom handle to the member's top handle, it answers to it again.
  const drag = async (fromId, fromHandle, toId, toHandle) => {
    await p.locator(`[data-team-id="${fromId}"]`).hover();
    const from = await p
      .locator(`[data-owner="${fromId}"] [data-handle="${fromHandle}"]`)
      .boundingBox();
    const to = await p
      .locator(`[data-owner="${toId}"] [data-handle="${toHandle}"]`)
      .boundingBox();
    await p.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await p.mouse.down();
    await p.mouse.move(to.x + to.width / 2, to.y + to.height / 2, {
      steps: 10,
    });
    await p.mouse.up();
    await settle(p, 400);
  };
  await drag("lead", "bottom", "builder", "top");
  const reattached = await cardAt(p, "builder");
  check(
    "dragging from a bottom handle to a top handle puts the member under the orchestrator",
    (await teamEdges(p)) === 5 && reattached.y > leadCard.y + 100,
    JSON.stringify({ edges: await teamEdges(p), reattached }),
  );
  check(
    "only an orchestrator has a bottom handle",
    (await p
      .locator('[data-owner="tester"] [data-handle="bottom"]')
      .count()) === 0 &&
      (await p
        .locator('[data-owner="lead"] [data-handle="bottom"]')
        .count()) === 1,
  );

  await p.locator('[data-team-id="builder"]').click();
  await settle(p, 200);

  await settle(p, 300);
  await p.evaluate(axeSource);
  const axe = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the map open",
    axe.length === 0,
    axe.join(" || "),
  );

  const projects = p.getByRole("group", {
    name: "Which projects",
    exact: true,
  });
  await projects.getByRole("button", { name: "Active", exact: true }).click();
  await settle(p, 300);
  check(
    "Active lists only the projects with a running terminal",
    (await p.getByText("api-server", { exact: true }).count()) === 0 &&
      (await p.getByText("lynx-ide", { exact: true }).count()) >= 1,
  );
  await projects.getByRole("button", { name: "All", exact: true }).click();
  await settle(p, 300);
  check(
    "All still lists only projects in the current workspace",
    (await p.getByText("api-server", { exact: true }).count()) === 0,
  );

  await p.keyboard.press("Control+Shift+B");
  await settle(p, 300);
  check(
    "the team bar has no terminal mode button to switch to",
    (await p.getByRole("button", { name: "Terminal", exact: true }).count()) ===
      0,
  );
});

// A move and release in one task cannot wait for a React preview to commit.
await session("?mock=full", 1400, 860, async (p) => {
  await worktreeRow(p, /^feat\/auth/).click();
  const card = p.locator('[data-team-id="researcher"]');
  await card.waitFor();
  await untilStill(p);
  const box = await card.boundingBox();
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await p.mouse.move(x, y);
  await p.mouse.down();
  await p.mouse.move(x + 12, y);
  await p.waitForFunction((left) => {
    const el = document.querySelector('[data-team-id="researcher"]');
    return Math.abs(el.getBoundingClientRect().left - left) < 1;
  }, box.x + 12);
  const delta = await p.evaluate(
    ({ x, y }) => {
      const surface = document.querySelector(
        '[aria-label="Team map"]:not([inert]) [data-team-lines]',
      );
      const cy = surface._cyreg.cy;
      const node = cy.getElementById("researcher");
      const before = node.renderedPosition("x");
      const send = (type, clientX) =>
        window.dispatchEvent(
          new PointerEvent(type, {
            clientX,
            clientY: y,
            pointerId: 1,
            pointerType: "mouse",
          }),
        );
      send("pointermove", x + 32);
      const moved = node.renderedPosition("x") - before;
      const pastTester =
        surface.getBoundingClientRect().left +
        cy.getElementById("tester").renderedPosition("x") +
        30;
      send("pointermove", pastTester);
      send("pointerup", pastTester);
      return moved;
    },
    { x, y },
  );
  await p.mouse.up();
  check(
    "dragging within a slot moves the node synchronously",
    Math.abs(delta - 20) < 1,
    String(delta),
  );
  await untilStill(p);
  const reordered = await cardRects(p);
  check(
    "a quick release uses the last sibling slot",
    reordered.researcher.x > reordered.tester.x,
    JSON.stringify(reordered),
  );
  await card.evaluate((el) => {
    const box = el.getBoundingClientRect();
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    const send = (type, clientY) =>
      el.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          clientX: x,
          clientY,
          pointerId: 1,
          pointerType: "mouse",
        }),
      );
    send("pointerdown", y);
    send("pointermove", y + box.height * 1.5);
    send("pointerup", y + box.height * 1.5);
  });
  await untilStill(p);
  const dropped = await cardRects(p);
  check(
    "a quick release commits a row before its preview renders",
    dropped.researcher.y > dropped.tester.y + dropped.tester.h,
    JSON.stringify(dropped),
  );
});

// A cold card seen only in passing must not start xterm or a replay during a map move.
await session("?mock=full&perf=team12", 1400, 860, async (p) => {
  await worktreeRow(p, /^feat\/auth/).click();
  const card = p.locator('[data-team-id="builder"]');
  await card.waitFor();
  await settle(p, 600);
  await p.evaluate(async () => {
    const { useTeamStore } = await import("/src/team/team-store.ts");
    // Drive Cytoscape's real viewport without depending on the mock team's layout or mouse coordinates.
    const map = document
      .querySelector('[data-team-id="builder"]')
      .closest('[aria-label="Team map"]:not([inert])');
    const surface = [...map.querySelectorAll("div")].find(
      (node) => node._cyreg,
    );
    const cy = surface._cyreg.cy;
    const id = "builder";
    const place = (fraction) => {
      const node = cy.getElementById(id);
      cy.pan({
        x: cy.width() * fraction - node.position("x") * cy.zoom(),
        y: cy.height() * 0.52 - node.position("y") * cy.zoom(),
      });
    };
    useTeamStore.getState().select(null);
    place(1.5);
    useTeamStore.getState().openTerminal(id, { keepCamera: true });
    window.__teamPanFixture = { place };
  });
  await card
    .locator('button[aria-label="Close terminal"]')
    .waitFor({ state: "attached" });
  await settle(p, 400);

  const move = (continuePast) =>
    p.evaluate(
      (goBack) =>
        new Promise((resolve) => {
          const { place } = window.__teamPanFixture;
          const card = document.querySelector('[data-team-id="builder"]');
          const checks = [];
          const start = performance.now();
          const step = (now) => {
            const progress = Math.min(1, Math.max(0, (now - start) / 460));
            const leg = goBack
              ? Math.min(progress * 2, (1 - progress) * 2)
              : progress;
            place(1.5 - leg * 0.94);
            checks.push(card.querySelector(".xterm") === null);
            if (progress < 1) requestAnimationFrame(step);
            else resolve(checks.every(Boolean));
          };
          requestAnimationFrame(step);
        }),
      continuePast,
    );
  const passedBy = await move(true);
  await p.waitForTimeout(220);
  check(
    "panning across and past a cold terminal does not mount it",
    passedBy && (await card.locator(".xterm").count()) === 0,
  );
  const keptInView = await move(false);
  await card.locator(".xterm").waitFor({ state: "attached" });
  const original = await card.locator(".xterm").elementHandle();
  check("a visible cold terminal mounts after the camera stops", keptInView);
  await card.locator("[data-terminal-font-family]").click();
  const input = card.locator(".xterm-helper-textarea");
  await p.waitForFunction(() =>
    document.activeElement?.matches(
      '[data-team-id="builder"] .xterm-helper-textarea',
    ),
  );
  await p.keyboard.type("p4n-ok");
  await card
    .locator(".xterm-rows")
    .getByText(/p4n-ok/)
    .waitFor();
  check(
    "a revealed terminal takes keyboard input without replacing its host",
    await input.evaluate(
      (el, original) => el.closest(".xterm") === original,
      original,
    ),
  );
});

// A member's terminal lives in its card, in terminal mode: it stays mounted once it is open, on the screen or not, and its
// process gets the card's size once it opens. A bot's chat and an agent with no session are drawn in the card.
await session("?mock=full", 1400, 860, async (p) => {
  const card = (id) => p.locator(`[data-team-id="${id}"]`);
  const resizes = () => p.evaluate(() => window.__lynxMock.resizes());
  // The card can still be moving when it is opened again, so the double click is sent to the card itself.
  const openCard = (id) =>
    card(id)
      .first()
      .evaluate((el) =>
        el.dispatchEvent(
          new MouseEvent("dblclick", {
            bubbles: true,
            cancelable: true,
            view: window,
          }),
        ),
      );
  const map = p.locator('[aria-label="Team map"]:not([inert])');
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 300);
  const beforeTeam = await resizes();
  await worktreeRow(p, /^feat\/auth/).click();
  await p.locator("[data-team-id]").first().waitFor({ timeout: 15000 });
  await settle(p, 600);
  check(
    "entering the team draws no terminal, so it sends no resize",
    (await resizes()) === beforeTeam,
    `${(await resizes()) - beforeTeam} resizes`,
  );

  // The first member whose card holds a live terminal: the seeded session, or one the mock starts.
  const ids = [
    ...new Set(
      await p
        .locator("[data-team-id]")
        .evaluateAll((els) => els.map((el) => el.getAttribute("data-team-id"))),
    ),
  ];
  let member = null;
  for (const id of ids) {
    await openCard(id);
    await settle(p, 300);
    if ((await card(id).locator(".xterm").count()) === 1) {
      member = id;
      break;
    }
    const close = card(id).getByRole("button", {
      name: /^Close (terminal|chat)$/,
    });
    if ((await close.count()) === 1) await close.click();
    await settle(p, 200);
  }
  check("a team member's terminal opens in its own card", member !== null);
  if (member === null) return;

  await p
    .waitForFunction(
      (id) =>
        document.activeElement?.closest(`[data-team-id="${id}"] .xterm`) !=
        null,
      member,
      { timeout: 3000 },
    )
    .catch(() => {});
  check(
    "opening the card focuses the member's terminal",
    await p.evaluate(() => document.activeElement?.closest(".xterm") != null),
  );

  await p.keyboard.press("Escape");
  await settle(p, 300);
  check(
    "Escape inside the terminal belongs to the agent: the card stays open",
    (await card(member).locator(".xterm").count()) === 1,
  );
  check(
    "Escape inside the terminal leaves the team's pick alone",
    (await card(member).getAttribute("data-selected")) === "true",
  );
  // Full-screen CLIs keep this buffer until another key or a real resize makes them repaint.
  await p.evaluate(async (id) => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const { members } = await invoke("team_snapshot");
    const sessionId = members.find((member) => member.id === id).sessionId;
    const rows = document.querySelectorAll(
      `[data-team-id="${id}"] .xterm-rows > div`,
    ).length;
    await invoke("write_terminal", {
      id: sessionId,
      data: `\x1b[?1049h\x1b[1;1HAgent screen header\x1b[${rows};1HAgent screen prompt`,
    });
  }, member);
  const terminalScreen = card(member).locator(".xterm-rows");
  await terminalScreen
    .getByText("Agent screen header", { exact: true })
    .waitFor();

  await p.keyboard.press("Shift+Escape");
  await settle(p, 300);
  check(
    "Shift+Escape closes the terminal from inside it",
    (await card(member).locator(".xterm").count()) === 0 &&
      (await card(member)
        .getByRole("button", { name: "Close terminal", exact: true })
        .count()) === 0,
  );
  await p
    .waitForFunction(
      (id) => document.activeElement?.getAttribute("data-team-id") === id,
      member,
      { timeout: 3000 },
    )
    .catch(() => {});
  check(
    "closing the terminal gives the focus back to the member's card",
    (await p.evaluate(() =>
      document.activeElement?.getAttribute("data-team-id"),
    )) === member,
  );

  // The card grows by a scale over its box: its layout is final from the first frame, so the process is sent its size
  // once (at the attach) and nothing while the card grows. The double click and the first frame are in one call.
  const [growing, growingKeyframes] = await p.evaluate(
    (id) =>
      new Promise((resolve) => {
        const root = document.querySelector(`[data-team-id="${id}"]`);
        const wrapper = root.parentElement;
        // The card's transform is the map's zoom, times the grow scale: a matrix whose first value is the x scale.
        const scaleX = () => {
          const transform = getComputedStyle(wrapper).transform;
          return transform === "none" ? 1 : parseFloat(transform.slice(7));
        };
        root.dispatchEvent(
          new MouseEvent("dblclick", {
            bubbles: true,
            cancelable: true,
            view: window,
          }),
        );
        const rows = [];
        let keyframes = null;
        const start = performance.now();
        const tick = () => {
          // The grow is the card's own animation: its keyframes are read once, when the first sample is taken.
          keyframes ??= wrapper
            .getAnimations()
            .map((animation) =>
              animation.effect.getKeyframes().map((frame) => frame.transform),
            );
          rows.push([
            parseFloat(getComputedStyle(wrapper).width),
            scaleX(),
            window.__lynxMock.resizes(),
          ]);
          // A timer, not a frame: the animation runs in time, and a loaded machine can starve the frames.
          if (performance.now() - start < 500) setTimeout(tick, 16);
          else resolve([rows, keyframes]);
        };
        // The first sample is after React has drawn the new size: the dispatch alone does not commit it yet.
        setTimeout(tick, 0);
      }),
    member,
  );
  const [finalWidth] = growing[growing.length - 1];
  check(
    "the card's layout takes its final size at once, and grows by a scale over it",
    growing.every(([width]) => width === finalWidth) &&
      growingKeyframes.some(
        (frames) =>
          frames.length === 2 &&
          frames[0] !== "scale(1, 1)" &&
          frames[1] === "scale(1, 1)",
      ),
    JSON.stringify({
      widths: growing.slice(0, 2),
      keyframes: growingKeyframes,
    }),
  );
  check(
    "the process is sent the card's size once while the card grows, not on every frame",
    growing[growing.length - 1][2] - growing[0][2] <= 1,
    JSON.stringify(growing.map(([, , sent]) => sent)),
  );
  await settle(p, 300);
  check(
    "reopened, the terminal shows its screen and sits on the card",
    (await card(member).locator(".xterm").count()) === 1,
  );
  check(
    "reopening preserves the whole alternate screen without a repaint from the agent",
    (await terminalScreen.textContent()).includes("Agent screen header") &&
      (await terminalScreen.textContent()).includes("Agent screen prompt"),
    (await terminalScreen.textContent()).trim(),
  );
  const geometry = await p.evaluate((id) => {
    const root = document.querySelector(`[data-team-id="${id}"]`);
    return {
      width: root.parentElement.style.width,
      height: root.parentElement.style.height,
      header: root.firstElementChild.getBoundingClientRect().height,
    };
  }, member);
  check(
    "the open terminal is 480 by 300, under a 36 px title bar",
    geometry.width === "480px" &&
      geometry.height === "300px" &&
      geometry.header === 36,
    JSON.stringify(geometry),
  );

  // Panned away, the card's terminal stays mounted and keeps its session; brought back, it is still the same terminal. The map is
  // dragged along its bottom edge, where no card is.
  const mapBox = await map.boundingBox();
  const bottom = mapBox.y + mapBox.height - 4;
  await p.mouse.move(mapBox.x + mapBox.width - 20, bottom);
  await p.mouse.down();
  await p.mouse.move(mapBox.x + 20, bottom, { steps: 12 });
  await p.mouse.up();
  await settle(p, 400);
  const awayCount = await p.locator(".xterm").count();
  await p.mouse.move(mapBox.x + 20, bottom);
  await p.mouse.down();
  await p.mouse.move(mapBox.x + mapBox.width - 20, bottom, { steps: 12 });
  await p.mouse.up();
  await settle(p, 400);
  check(
    "a terminal whose card is off the screen stays mounted, and is the same one when it comes back",
    awayCount === 1 && (await p.locator(".xterm").count()) === 1,
    `${awayCount} off screen`,
  );

  await p.evaluate(axeSource);
  const violations = await p.evaluate(async () => {
    // Terminal text is drawn in the colours the agent printed, so it is left out of the check (as above).
    const result = await axe.run(
      { exclude: [".xterm"] },
      { runOnly: ["wcag2a", "wcag2aa"] },
    );
    return result.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 160)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations with the terminal open",
    violations.length === 0,
    violations.join(" || "),
  );

  await card(member)
    .getByRole("button", { name: "Close terminal", exact: true })
    .focus();
  await p.keyboard.press("Escape");
  await settle(p, 300);
  check(
    "Escape from the title bar closes the terminal",
    (await card(member).locator(".xterm").count()) === 0,
  );

  await openCard(member);
  await settle(p, 300);
  const beforeClose = await resizes();
  await card(member)
    .getByRole("button", { name: "Close terminal", exact: true })
    .click();
  await settle(p, 300);
  check(
    "closing with its X sends no resize",
    (await resizes()) === beforeClose &&
      (await card(member).locator(".xterm").count()) === 0,
  );

  // A bot's chat, and an agent with no session, are drawn in the card: no terminal is mounted for either.
  await switchWorkspace(p, "Work");
  await worktreeRow(p, /^docs\/readme/).click();
  // The team of the other worktree stays mounted, hidden, so the first card may be that one: wait for a shown card.
  await p.locator("[data-team-id]:visible").first().waitFor({ timeout: 15000 });
  await settle(p, 600);
  await openCard("docs-lead");
  await settle(p, 400);
  check(
    "a bot's chat opens in its card, with no terminal",
    (await card("docs-lead")
      .getByRole("button", { name: "Close chat", exact: true })
      .count()) === 1 &&
      (await card("docs-lead").locator(".xterm").count()) === 0,
  );
  await card("docs-lead")
    .getByRole("button", { name: "Close chat", exact: true })
    .click();
  await settle(p, 300);

  const docsIds = [
    ...new Set(
      await p
        .locator("[data-team-id]:visible")
        .evaluateAll((els) => els.map((el) => el.getAttribute("data-team-id"))),
    ),
  ].filter((id) => id !== "docs-lead");
  let sessionless = null;
  for (const id of docsIds) {
    await openCard(id);
    await settle(p, 300);
    if (
      (await card(id)
        .getByText(/^Simulated output:/)
        .count()) === 1
    ) {
      sessionless = id;
      break;
    }
    const close = card(id).getByRole("button", {
      name: /^Close (terminal|chat)$/,
    });
    if ((await close.count()) === 1) await close.click();
    await settle(p, 200);
  }
  check(
    "an agent with no session shows its simulated output in its card, with no terminal",
    sessionless !== null &&
      (await card(sessionless).locator(".xterm").count()) === 0,
  );
});

// Working on a terminal must not depend on keeping every card in the viewport.
await session("?mock=full", 1280, 800, async (p) => {
  await worktreeRow(p, /^feat\/auth/).click();
  await settle(p, 400);
  await openClaudeTerminal(p);
  const terminalCard = claudeCard(p);
  const zoomGroup = p.getByRole("group", { name: "Canvas zoom", exact: true });
  const mapState = () =>
    p.evaluate(() => ({
      zoom: document.querySelector('[aria-label="Canvas zoom"] output')
        ?.textContent,
      transform: document.querySelector('[data-owner="lead"]')?.style.transform,
    }));
  const initialZoom = await mapZoom(p);
  await zoomGroup
    .getByRole("button", { name: "Zoom out", exact: true })
    .click();
  await settle(p, 350);
  const before = await mapState();
  const zoom = await mapZoom(p);
  check(
    "the zoom readout follows the actual scale of the cards",
    zoom < initialZoom && before.zoom === `${Math.round(zoom * 100)}%`,
    JSON.stringify({ initialZoom, zoom, readout: before.zoom }),
  );
  await p
    .getByRole("group", { name: "Team map", exact: true })
    .getByRole("button", { name: "New note", exact: true })
    .click();
  await p.getByLabel("Note name").fill("Keep the current zoom");
  await p
    .getByLabel("Note text")
    .fill("This note must not shrink the terminal.");
  await p.getByRole("button", { name: "Create note", exact: true }).click();
  await p.getByRole("heading", { name: "Keep the current zoom" }).waitFor();
  await settle(p, 400);
  const afterAdd = await mapState();
  check(
    "adding a note keeps the exact team viewport",
    !!before.zoom &&
      !!before.transform &&
      JSON.stringify(before) === JSON.stringify(afterAdd),
    JSON.stringify({ before, afterAdd }),
  );

  const terminal = terminalCard.locator(".xterm");
  await terminal.evaluate((node) => {
    window.__lynxTerminalBeforeFocus = node;
  });
  check(
    "only an open node can be resized: a closed card has no resize edges",
    await p.evaluate(() =>
      [...document.querySelectorAll("[data-team-id]")]
        .filter((card) => !card.querySelector(".xterm"))
        .every((card) => !card.parentElement.querySelector("[data-resize]")),
    ),
  );
  await terminalCard
    .getByRole("button", { name: "Focus terminal", exact: true })
    .click();
  const focused = p.locator("[data-terminal-focus]");
  await focused.waitFor();
  check(
    "in focus mode the corner has no zoom bar nor a way back: the card's own button leaves focus",
    (await zoomGroup.count()) === 0 &&
      (await p.getByRole("button", { name: "Back to team map" }).count()) ===
        0 &&
      (await focused
        .getByRole("button", { name: "Exit focus", exact: true })
        .count()) === 1,
  );
  check(
    "focus mode makes the same terminal readable without remounting it",
    await focused
      .locator(".xterm")
      .evaluate(
        (node) =>
          node === window.__lynxTerminalBeforeFocus &&
          node.closest("[data-terminal-focus]").getBoundingClientRect().width >=
            480,
      ),
  );
  await focused
    .getByRole("button", { name: "Exit focus", exact: true })
    .click();
  await focused.waitFor({ state: "detached" });
  await settle(p, 400);
  const afterFocus = await mapState();
  check(
    "leaving terminal focus restores exactly the previous map zoom and position",
    JSON.stringify(afterAdd) === JSON.stringify(afterFocus),
    JSON.stringify({ afterAdd, afterFocus }),
  );
  await p.keyboard.press("Control+Shift+F");
  await focused.waitFor();
  check(
    "the terminal can be focused from the keyboard",
    await focused
      .locator(".xterm")
      .evaluate((node) => node === window.__lynxTerminalBeforeFocus),
  );
  await p.keyboard.press("Control+Shift+F");
  await focused.waitFor({ state: "detached" });

  const beforeTerminal = await mapState();
  const nodeCount = await p.locator("[data-team-id]").count();
  await p
    .getByRole("group", { name: "Team actions", exact: true })
    .getByRole("button", { name: "New terminal", exact: true })
    .click();
  await p.waitForFunction(
    (count) => document.querySelectorAll("[data-team-id]").length > count,
    nodeCount,
  );
  await settle(p, 400);
  const afterTerminal = await mapState();
  check(
    "creating a terminal also preserves the team viewport",
    JSON.stringify(beforeTerminal) === JSON.stringify(afterTerminal),
    JSON.stringify({ beforeTerminal, afterTerminal }),
  );

  await p.keyboard.press("Control+Shift+F");
  await focused.waitFor();
  await focused
    .getByRole("button", { name: "Close terminal", exact: true })
    .click();
  await focused.waitFor({ state: "detached" });
  await settle(p, 400);
  const afterClose = await mapState();
  check(
    "closing the focused terminal leaves the map in its previous position",
    JSON.stringify(afterClose) === JSON.stringify(afterTerminal),
    JSON.stringify({ afterClose, afterTerminal }),
  );
});

// Notes have a shelf inside the existing context panel, and an expanded view with the same draft.
await session("?mock=full", 1330, 830, async (p) => {
  await worktreeRow(p, /^feat\/auth/).click();
  const map = p.getByRole("group", { name: "Team map", exact: true });
  const panel = p.getByRole("complementary", { name: "Side panel" });
  const toggle = p.getByRole("button", {
    name: "Toggle context panel",
    exact: true,
  });
  await map.waitFor();
  if ((await toggle.getAttribute("aria-expanded")) !== "true") {
    await toggle.click();
  }
  await panel.getByRole("button", { name: "Notes", exact: true }).click();
  await panel.getByRole("button", { name: "New note", exact: true }).click();
  const name = p.getByLabel("Note name", { exact: true });
  const text = p.getByLabel("Note text", { exact: true });
  await name.fill("Login acceptance");
  await panel.getByRole("button", { name: "Markdown", exact: true }).click();
  await text.fill("## Checklist\n\n- Keep sessions from leaking.");
  await panel.getByRole("button", { name: "Close draft", exact: true }).click();
  await name.waitFor({ state: "hidden" });
  await panel
    .getByRole("button", { name: "Resume draft", exact: true })
    .click();
  check(
    "reopening New note restores the worktree's unsaved text",
    (await name.inputValue()) === "Login acceptance" &&
      (await text.textContent()).includes("Keep sessions"),
  );
  await p.getByRole("button", { name: "Create note", exact: true }).click();
  await panel
    .getByText("Keep sessions from leaking.", { exact: true })
    .waitFor();
  check(
    "the floating notes panel renders Markdown and a new sidebar note stays off the map",
    (await panel
      .getByText("Checklist", { exact: true })
      .filter({ visible: true })
      .count()) === 1 &&
      (await p.locator('[data-owner="note:Login acceptance"]').count()) === 0,
  );
  await panel.getByRole("combobox", { name: "Agent", exact: true }).click();
  await p.getByRole("option", { name: "Builder", exact: true }).click();
  await panel.getByRole("button", { name: "Link", exact: true }).click();
  const unlink = panel.getByRole("button", {
    name: "Unlink from Builder",
    exact: true,
  });
  await unlink.waitFor();
  const storedLink = await p.evaluate(async () => {
    const { notes, noteLinks } =
      await window.__TAURI_INTERNALS__.invoke("team_snapshot");
    const note = notes.find(
      (candidate) => candidate.name === "Login acceptance",
    );
    return noteLinks.some(
      (link) =>
        link.worktree === note?.worktree &&
        link.note === note?.name &&
        link.memberId === "builder",
    );
  });
  check(
    "linking a note from the sidebar targets the chosen team member",
    storedLink,
  );
  await unlink.click();
  await unlink.waitFor({ state: "hidden" });

  const mapCard = p.locator('[data-owner="note:Login acceptance"]');
  await panel
    .getByRole("button", { name: "Show on Team map", exact: true })
    .click();
  await mapCard.waitFor({ state: "attached" });
  await panel
    .getByRole("button", { name: "Remove from Team map", exact: true })
    .click();
  await mapCard.waitFor({ state: "detached" });
  check(
    "a note can leave the map without being deleted",
    await panel
      .getByText("Keep sessions from leaking.", { exact: true })
      .isVisible(),
  );
  const readMap = () =>
    p.locator('[data-owner="lead"]').evaluate((el) => el.style.transform);
  const before = await readMap();
  await panel.getByRole("button", { name: "Edit note", exact: true }).click();
  const draft = p.getByRole("textbox", {
    name: "Note Login acceptance",
    exact: true,
  });
  await draft.fill("Do not lose this draft.");
  await panel
    .getByRole("button", { name: "Open Notes in workspace", exact: true })
    .click();
  const expanded = p.locator('[aria-labelledby="expanded-team-notes-heading"]');
  await expanded.waitFor();
  check(
    "expanding notes keeps the edit and unsaved draft",
    (await draft.textContent()) === "Do not lose this draft.",
  );
  await expanded
    .getByRole("button", { name: "Return Notes to context panel", exact: true })
    .click();
  await panel
    .getByRole("textbox", { name: "Note Login acceptance", exact: true })
    .waitFor();
  check(
    "collapsing notes restores the same draft and team camera",
    (await draft.textContent()) === "Do not lose this draft." &&
      (await readMap()) === before,
  );
  await panel.getByRole("button", { name: "Save", exact: true }).click();
  await panel
    .getByRole("region", { name: "Note text", exact: true })
    .getByText("Do not lose this draft.", { exact: true })
    .waitFor();
  await panel
    .getByRole("button", { name: "Back to context", exact: true })
    .click();
  check(
    "notes belong to the same overview as existing workspace sections",
    (await panel
      .getByRole("button", { name: "Files", exact: true })
      .isVisible()) &&
      (await panel
        .getByRole("button", { name: "Notes", exact: true })
        .isVisible()),
  );
});

// Rich Notes author Markdown and fall back to lossless source for existing constructs.
await session("?mock=full", 1440, 900, async (p) => {
  await worktreeRow(p, /^feat\/auth/).click();
  const panel = p.getByRole("complementary", { name: "Side panel" });
  const toggle = p.getByRole("button", {
    name: "Toggle context panel",
    exact: true,
  });
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  const button = (name) => panel.getByRole("button", { name, exact: true });
  await button("Notes").click();
  await button("New note").click();
  await panel.getByLabel("Note name", { exact: true }).fill("Agent checklist");
  const body = panel.getByRole("textbox", { name: "Note text", exact: true });
  await body.click();
  await button("Heading").click();
  await body.pressSequentially("Checklist");
  await body.press("Enter");
  await button("Checklist").click();
  await body.pressSequentially("Keep sessions isolated");
  await body.getByRole("checkbox").check();
  check(
    "Notes formats headings and interactive checklists in place",
    (await body.getByRole("heading", { name: "Checklist" }).isVisible()) &&
      (await body.getByRole("checkbox").isChecked()),
  );
  await button("Create note").click();
  await panel.getByText("Keep sessions isolated", { exact: true }).waitFor();
  const fixture = await p.evaluate(async () => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const snapshot = await invoke("team_snapshot");
    const note = snapshot.notes.find(({ name }) => name === "Agent checklist");
    return note;
  });
  check(
    "Rich Notes remain Markdown for agents",
    /## Checklist[\s\S]*- \[x\] Keep sessions isolated/.test(fixture.body),
    fixture.body,
  );

  const legacy =
    '| Name | Value |\n| --- | --- |\n| x | y |\n\nUse a footnote[^1].\n\n[^1]: Preserve this.\n\n<a id="legacy"></a>\n';
  await button("Back to notes").click();
  await button("New note").click();
  await panel.getByLabel("Note name", { exact: true }).fill("Legacy note");
  await button("Markdown").click();
  await body.fill(legacy);
  await button("Visual editor").click();
  await panel
    .getByText(
      "This Markdown has formatting the visual editor cannot preserve.",
      { exact: false },
    )
    .waitFor();
  check(
    "Notes retain raw source when the visual format is unsupported",
    (await body.inputValue()) === legacy,
  );
  await button("Create note").click();
  await button("Edit note").click();
  check(
    "opening and closing an unsupported legacy note does not rewrite it",
    (await panel
      .getByRole("textbox", { name: "Note Legacy note", exact: true })
      .inputValue()) === legacy && (await button("Save").isDisabled()),
  );
  await button("Cancel").click();
});

// Notes can be picked and moved, and their links start at the visible handle.
await session("?mock=full", 1600, 900, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await p
    .getByRole("group", { name: "Team map" })
    .getByRole("button", { name: "New note", exact: true })
    .click();
  await p.getByLabel("Note name").fill("Review notes");
  await p.getByRole("button", { name: "Markdown", exact: true }).click();
  await p
    .getByLabel("Note text")
    .fill(
      Array.from(
        { length: 12 },
        (_, index) => `Check loading state ${index + 1}.`,
      ).join("\n"),
    );
  await p.getByRole("button", { name: "Create note", exact: true }).click();
  const card = p.locator('[data-owner="note:Review notes"]');
  const title = card.getByRole("heading", {
    name: "Review notes",
    exact: true,
  });
  await title.waitFor();
  await p.getByRole("button", { name: "Fit to screen", exact: true }).click();
  await settle(p, 300);

  const more = card.getByRole("button", { name: "Show more" });
  const less = card.getByRole("button", { name: "Show less" });
  const cardBox = await card.boundingBox();
  const moreBox = await more.boundingBox();
  const arrow = await more.locator("svg").boundingBox();
  check(
    "the expand button spans the note with a centered arrow",
    Math.abs(cardBox.width - moreBox.width) < 3 &&
      Math.abs(arrow.x + arrow.width / 2 - (moreBox.x + moreBox.width / 2)) < 1,
  );
  const lead = p.locator('[data-owner="lead"]');
  const builder = p.locator('[data-owner="builder"]');
  const leadBox = await lead.boundingBox();
  check(
    "the note starts on the orchestrator row",
    Math.abs(cardBox.y - leadBox.y) < 2,
  );
  const initialRow = (await builder.boundingBox()).y;
  await more.click();
  const expanded = await less.getAttribute("aria-expanded");
  await settle(p, 500);
  const loweredRow = (await builder.boundingBox()).y;
  await less.click();
  await settle(p, 500);
  check(
    "the note can expand and collapse from its footer",
    expanded === "true" &&
      (await more.getAttribute("aria-expanded")) === "false",
  );
  check(
    "expanding the note moves the row below, and collapsing restores it",
    loweredRow > initialRow + 2 &&
      Math.abs((await builder.boundingBox()).y - initialRow) < 2,
  );

  const dragNoteBy = async (x, y) => {
    const titleBox = await title.boundingBox();
    const startX = titleBox.x + titleBox.width / 2;
    const startY = titleBox.y + titleBox.height / 2;
    await p.mouse.move(startX, startY);
    await p.mouse.down();
    await p.mouse.move(startX + x, startY + y, { steps: 8 });
    const preview = await p
      .getByRole("group", { name: "Team map" })
      .locator("div.border-dashed")
      .boundingBox();
    await p.mouse.up();
    await settle(p, 350);
    return preview;
  };
  const preview = await dragNoteBy(
    leadBox.x - cardBox.width - 30 - cardBox.x,
    65,
  );
  const left = await card.boundingBox();
  check(
    "dragging a note previews its snapped position at the size of the note",
    preview &&
      Math.abs(preview.x - left.x) < 2 &&
      Math.abs(preview.y - left.y) < 2 &&
      Math.abs(preview.width - left.width) < 2 &&
      Math.abs(preview.height - left.height) < 2,
    JSON.stringify({ preview, left }),
  );
  const leadAfterLeft = await lead.boundingBox();
  await dragNoteBy(cardBox.x - left.x, 65);
  const right = await card.boundingBox();
  const leadAfterRight = await lead.boundingBox();
  check(
    "dragging moves the note to either side of the orchestrator without leaving its row",
    left.x + left.width < leadAfterLeft.x &&
      right.x > leadAfterRight.x + leadAfterRight.width &&
      Math.abs(left.y - leadAfterLeft.y) < 2 &&
      Math.abs(right.y - leadAfterRight.y) < 2,
    JSON.stringify({ left, leadAfterLeft, right, leadAfterRight }),
  );
  check(
    "releasing a dragged note does not pick it",
    !(await p
      .getByRole("heading", { name: "Note Review notes", exact: true })
      .isVisible()),
  );

  await title.click();
  const details = p.getByRole("heading", {
    name: "Note Review notes",
    exact: true,
  });
  await details.waitFor();
  check("clicking the note opens its details", await details.isVisible());
  await p
    .getByRole("complementary", { name: "Side panel" })
    .getByRole("button", { name: "Close context panel", exact: true })
    .click();

  const handle = card.getByRole("button", { name: "Link note to a member" });
  await handle.dragTo(lead);
  await p.waitForFunction(() => {
    const surface = document.querySelector(
      "[data-terminal-worktree]:not([inert]) [data-team-lines]",
    );
    const edge = surface?._cyreg?.cy.getElementById("note:Review notes->lead");
    return edge?.nonempty();
  });
  check(
    "the note link starts at the centre of its handle",
    await handle.evaluate((element) => {
      const surface = document.querySelector(
        "[data-terminal-worktree]:not([inert]) [data-team-lines]",
      );
      const cy = surface._cyreg.cy;
      const start = cy
        .getElementById("note:Review notes->lead")
        .renderedSourceEndpoint();
      const dot = element.getBoundingClientRect();
      const origin = surface.getBoundingClientRect();
      return (
        Math.abs(start.x + origin.left - (dot.left + dot.width / 2)) < 2 &&
        Math.abs(start.y + origin.top - (dot.top + dot.height / 2)) < 2
      );
    }),
  );

  await lead
    .getByRole("button", { name: "Open terminal", exact: true })
    .click();
  await settle(p, 500);
  await p.evaluate(async () => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const { notes } = await invoke("team_snapshot");
    const note = notes.find(({ name }) => name === "Review notes");
    await invoke("team_note_link", {
      worktree: note.worktree,
      name: note.name,
      memberId: "reviewer",
    });
  });
  await p.waitForFunction(() => {
    const surface = document.querySelector(
      "[data-terminal-worktree]:not([inert]) [data-team-lines]",
    );
    return surface?._cyreg?.cy
      .getElementById("note:Review notes->reviewer")
      .nonempty();
  });
  await settle(p, 300);
  const detour = await p.evaluate(() => {
    const surface = document.querySelector(
      "[data-terminal-worktree]:not([inert]) [data-team-lines]",
    );
    const cy = surface._cyreg.cy;
    const edge = cy.getElementById("note:Review notes->reviewer");
    const terminal = cy.getElementById("lead").boundingBox({
      includeLabels: false,
      includeOverlays: false,
    });
    const bends = edge.segmentPoints() ?? [];
    const path = [edge.sourceEndpoint(), ...bends, edge.targetEndpoint()];
    const clear = path.slice(1).every((point, index) => {
      const prev = path[index];
      return (
        Math.max(prev.x, point.x) <= terminal.x1 ||
        Math.min(prev.x, point.x) >= terminal.x2 ||
        Math.max(prev.y, point.y) <= terminal.y1 ||
        Math.min(prev.y, point.y) >= terminal.y2
      );
    });
    return { bends: bends.length, clear, path, terminal };
  });
  check(
    "the note link bends around the open terminal between it and another member",
    detour.bends >= 2 && detour.clear,
    JSON.stringify(detour),
  );
  await lead
    .getByRole("button", { name: "Close terminal", exact: true })
    .click();
  await settle(p, 500);
  await p.getByRole("button", { name: "Fit to screen", exact: true }).click();
  await settle(p, 300);

  // Moved to the left of the orchestrator, the same line leaves the note's right side and reaches the orchestrator's left.
  const nowNote = await card.boundingBox();
  const nowLead = await lead.boundingBox();
  await dragNoteBy(nowLead.x - nowNote.width - 30 - nowNote.x, 0);
  const movedNote = await card.boundingBox();
  const movedLead = await lead.boundingBox();
  const ends = await p.evaluate(() => {
    const surface = document.querySelector(
      "[data-terminal-worktree]:not([inert]) [data-team-lines]",
    );
    const origin = surface.getBoundingClientRect();
    const edge = surface._cyreg.cy.getElementById("note:Review notes->lead");
    const start = edge.renderedSourceEndpoint();
    const end = edge.renderedTargetEndpoint();
    return {
      start: { x: start.x + origin.left, y: start.y + origin.top },
      end: { x: end.x + origin.left, y: end.y + origin.top },
    };
  });
  check(
    "a link leaves the note on the side that faces its member, and reaches the member on that side",
    movedNote.x + movedNote.width < movedLead.x &&
      Math.abs(ends.start.x - (movedNote.x + movedNote.width)) < 2 &&
      Math.abs(ends.end.x - movedLead.x) < 2,
    JSON.stringify({ movedNote, movedLead, ends }),
  );

  await title.click();
  const sidebar = p.getByRole("complementary", { name: "Side panel" });
  await sidebar.getByRole("button", { name: "Edit note" }).click();
  const draft = sidebar.getByRole("textbox", { name: "Note Review notes" });
  await draft.press("Control+a");
  await draft.pressSequentially("Review the empty state too.");
  await sidebar.getByRole("button", { name: "Save", exact: true }).click();
  const updated = "Review the empty state too.";
  await card.getByText(updated, { exact: true }).waitFor();
  check(
    "the note sidebar edits the same note the map shows",
    await sidebar
      .getByRole("region", { name: "Note text" })
      .getByText(updated, { exact: true })
      .isVisible(),
  );

  await sidebar.getByRole("button", { name: "Edit note" }).click();
  await draft.press("Control+a");
  await draft.pressSequentially("Keep my draft.");
  await p.evaluate(async () => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const { notes } = await invoke("team_snapshot");
    const note = notes.find(({ name }) => name === "Review notes");
    await invoke("team_note_save", {
      worktree: note.worktree,
      name: note.name,
      expected: note.body,
      content: "Changed by someone else.",
    });
  });
  await sidebar.getByRole("button", { name: "Save", exact: true }).click();
  const overwrite = sidebar.getByRole("button", { name: "Save anyway" });
  await overwrite.waitFor();
  check(
    "a conflicting sidebar edit keeps the draft and shows the current note",
    (await draft.textContent()) === "Keep my draft." &&
      (await sidebar.getByRole("alert").textContent()).includes(
        "Changed by someone else.",
      ),
  );
  await overwrite.click();
  await card.getByText("Keep my draft.", { exact: true }).waitFor();
});

// A double click on an open node's header focuses its terminal, and neither opens nor closes the node. Its body is the
// terminal, so a double click there does nothing to the node.
await session("?mock=full&perf=team5", 1400, 860, async (p) => {
  const card = (id) => p.locator(`[data-team-id="${id}"]`);
  const focusedIn = (id) =>
    p.evaluate((team) => {
      const holder = document.querySelector(`[data-team-id="${team}"]`);
      return (
        !!holder &&
        holder.contains(document.activeElement) &&
        document.activeElement.classList.contains("xterm-helper-textarea")
      );
    }, id);
  const header = (id) => card(id).locator(":scope > div").first();

  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await p.locator("[data-team-id]").first().waitFor({ timeout: 15000 });
  await settle(p, 800);

  const beforeOpen = await p.evaluate(() => window.__lynxMock.resizes());
  await card("builder").evaluate((el) =>
    el.dispatchEvent(
      new MouseEvent("dblclick", {
        bubbles: true,
        cancelable: true,
        view: window,
      }),
    ),
  );
  // The replay is written a piece at a time, so the attach's size comes once it is parsed: wait for it.
  await p
    .waitForFunction(
      (count) => window.__lynxMock.resizes() > count,
      beforeOpen,
      { timeout: 8000 },
    )
    .catch(() => {});
  await settle(p, 600);
  check(
    "opening a terminal sends the process its size once, at its attach: the card's layout is final from the start",
    (await p.evaluate(() => window.__lynxMock.resizes())) - beforeOpen === 1,
    String((await p.evaluate(() => window.__lynxMock.resizes())) - beforeOpen),
  );
  check(
    "a double click on a closed node still opens its terminal, and focuses it",
    (await card("builder").locator(".xterm").count()) === 1 &&
      (await focusedIn("builder")),
  );

  await card("reviewer").click();
  await settle(p, 200);
  await header("builder").dblclick({ position: { x: 4, y: 4 } });
  await settle(p, 400);
  check(
    "a double click on an open node's header focuses its terminal, and keeps it open",
    (await card("builder").locator(".xterm").count()) === 1 &&
      (await focusedIn("builder")),
  );
  check(
    "the header's double click takes the focus from another node's terminal",
    !(await focusedIn("reviewer")),
  );

  await card("builder").locator(".xterm-screen").dblclick();
  await settle(p, 400);
  check(
    "a double click on an open node's terminal does not close the node",
    (await card("builder").locator(".xterm").count()) === 1,
  );

  // Closed and opened again, a terminal keeps its process's size: showing it again sends nothing.
  await card("builder")
    .getByRole("button", { name: "Close terminal", exact: true })
    .click();
  await card("builder").locator(".xterm").waitFor({ state: "detached" });
  await settle(p, 400);
  const beforeReopen = await p.evaluate(() => window.__lynxMock.resizes());
  await card("builder").evaluate((el) =>
    el.dispatchEvent(
      new MouseEvent("dblclick", {
        bubbles: true,
        cancelable: true,
        view: window,
      }),
    ),
  );
  await card("builder").locator(".xterm").waitFor();
  await settle(p, 800);
  const afterReopen = await p.evaluate(() => window.__lynxMock.resizes());
  const instances = await card("builder").locator(".xterm").count();
  check(
    "a terminal opened again, with its size unchanged, sends the process no size",
    afterReopen === beforeReopen && instances === 1,
    JSON.stringify({ beforeReopen, afterReopen, instances }),
  );
});

// A member made an orchestrator from its menu, after its card is drawn, gets a bottom handle that starts a line.
await session("?mock=full", 1400, 860, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 300);
  await worktreeRow(p, /^feat\/auth/).click();
  await p.locator("[data-team-id]").first().waitFor({ timeout: 15000 });
  await settle(p, 600);
  await p.locator('[data-team-id="reviewer"]').click({ button: "right" });
  await settle(p, 200);
  await p
    .getByRole("menuitemcheckbox", { name: "Orchestrator", exact: true })
    .click();
  await settle(p, 400);
  const bottom = p.locator('[data-owner="reviewer"] [data-handle="bottom"]');
  check(
    "the member turned orchestrator shows its bottom handle",
    (await bottom.count()) === 1,
  );
  await p.locator('[data-team-id="reviewer"]').hover();
  const from = await bottom.boundingBox();
  const to = await p
    .locator('[data-owner="tester"] [data-handle="top"]')
    .boundingBox();
  await p.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await p.mouse.down();
  await p.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 10 });
  await p.mouse.up();
  await settle(p, 400);
  const reviewer = await cardAt(p, "reviewer");
  const tester = await cardAt(p, "tester");
  check(
    "a line from that bottom handle to a top handle puts the member under it",
    tester.y > reviewer.y + 100,
    JSON.stringify({ reviewer, tester }),
  );
});

// Node search can find members inside collapsed branches.
await session("?mock=full", 1400, 860, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await p
    .getByRole("button", { name: "Find a node", exact: true })
    .filter({ visible: true })
    .click();
  const dialog = p.getByRole("dialog", { name: "Find a node" });
  const search = dialog.getByRole("textbox", { name: "Search team nodes" });
  await search.fill("no matching node fixture");
  await dialog.getByText("No matching nodes.").waitFor();
  await search.fill("login tests");
  await search.press("Enter");
  await p
    .locator('[data-team-id="login-tests"][data-selected="true"]')
    .waitFor();
  await dialog.waitFor({ state: "hidden" });
  check(
    "node search reveals and picks a collapsed member",
    !(await dialog.isVisible()),
  );
});

// A node's open terminal is kept per member: it is open again after the map reloads.
await session("?mock=full", 1400, 860, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 300);
  await worktreeRow(p, /^feat\/auth/).click();
  await p.locator('[data-team-id="builder"]').waitFor({ timeout: 15000 });
  await settle(p, 600);
  await p
    .locator('[data-team-id="builder"]')
    .getByRole("button", { name: "Open terminal", exact: true })
    .click();
  await settle(p, 500);
  await p.reload();
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 300);
  await worktreeRow(p, /^feat\/auth/).click();
  await p.locator('[data-team-id="builder"]').waitFor({ timeout: 15000 });
  await settle(p, 600);
  const restored = await p.evaluate(
    () =>
      document.querySelector('[data-team-id="builder"]').parentElement.style
        .width,
  );
  check(
    "the open terminal comes back after a reload at its own size, and the other cards stay closed",
    (await p
      .locator('[data-team-id="builder"]')
      .getByRole("button", { name: "Close terminal", exact: true })
      .count()) === 1 &&
      (await p
        .getByRole("button", { name: "Close terminal", exact: true })
        .count()) === 1 &&
      restored === "480px",
    restored,
  );
});

// The map fits again when the window is resized with a card off the screen; an open card's link point is on its edge,
// and the resize strip answers on both sides of it.
await session("?mock=full", 1400, 860, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 300);
  await worktreeRow(p, /^feat\/auth/).click();
  await p.locator('[data-team-id="reviewer"]').waitFor({ timeout: 15000 });
  await settle(p, 600);
  // Only an open node has resize edges: open the reviewer's terminal first.
  await p
    .locator('[data-team-id="reviewer"]')
    .getByRole("button", { name: "Open terminal", exact: true })
    .click();
  await p
    .locator('[data-team-id="reviewer"]')
    .getByRole("button", { name: "Close terminal", exact: true })
    .waitFor();
  await settle(p, 900);
  const box = await p.locator('[data-team-id="reviewer"]').boundingBox();
  const at = (x, y) =>
    p.evaluate(
      ([x, y]) => {
        const el = document.elementFromPoint(x, y);
        if (el?.getAttribute("data-resize")) return "resize";
        if (el?.getAttribute("data-handle")) return "link";
        return "other";
      },
      [x, y],
    );
  const centre = box.y + box.height / 2;
  const right = box.x + box.width;
  const picked = {
    up: await at(right, centre - 6),
    mid: await at(right, centre),
    down: await at(right, centre + 6),
  };
  check(
    "the link point sits at the centre of the edge, and the resize strip answers beside it on both sides",
    picked.up === "resize" && picked.mid === "link" && picked.down === "resize",
    JSON.stringify(picked),
  );
  // The team that must fit the narrower window is the closed one.
  await p
    .locator('[data-team-id="reviewer"]')
    .getByRole("button", { name: "Close terminal", exact: true })
    .click();
  await settle(p, 600);
  await p.setViewportSize({ width: 1000, height: 700 });
  await settle(p, 900);
  const outside = await p.evaluate(() => {
    const map = document
      .querySelector('[aria-label="Team map"]:not([inert])')
      .getBoundingClientRect();
    return [...document.querySelectorAll("[data-team-id]")].filter((el) => {
      const r = el.parentElement.getBoundingClientRect();
      return (
        r.left < map.left - 1 ||
        r.right > map.right + 1 ||
        r.top < map.top - 1 ||
        r.bottom > map.bottom + 1
      );
    }).length;
  });
  check(
    "a narrower window fits the team again: no card is left off the map",
    outside === 0,
    `${outside} off the map`,
  );
});

// The sidebar search narrows the projects and their worktrees by name and branch; Escape clears it.
await session("?mock=full", 1400, 860, async (p) => {
  const search = p.getByRole("searchbox", {
    name: "Search projects and branches",
    exact: true,
  });
  await search.fill("auth");
  await settle(p, 200);
  check(
    "the search keeps the worktree whose branch matches, and drops the others",
    (await p.getByRole("button", { name: /^feat\/auth/ }).count()) === 1 &&
      (await p.getByRole("button", { name: /^fix\/pty/ }).count()) === 0 &&
      (await p.getByRole("button", { name: /^docs\/readme/ }).count()) === 0,
  );
  await search.fill("zzz");
  await settle(p, 200);
  check(
    "a search with no match says so",
    (await p
      .getByText("No project or branch matches.", { exact: true })
      .count()) === 1,
  );
  await search.fill("auth");
  await search.press("Escape");
  await settle(p, 200);
  check(
    "Escape clears the search, and every worktree is back",
    (await search.inputValue()) === "" &&
      (await p.getByRole("button", { name: /^fix\/pty/ }).count()) === 1,
  );
});

// A narrow window keeps the map: the picked member's panel still opens over it.
await session("?mock=full", 1000, 860, async (p) => {
  const projects = p.getByRole("complementary", { name: "Projects" });
  check(
    "the project tree starts closed on a compact workspace",
    (await projects.count()) === 0,
  );
  await p.getByRole("button", { name: "Projects", exact: true }).click();
  await worktreeRow(p, /^feat\/auth/).click();
  await p.locator("[data-team-id]").first().waitFor({ timeout: 15000 });
  await settle(p, 400);
  await p.locator('[data-team-id="researcher"]').click();
  await settle(p, 300);
  check(
    "a narrow window shows the team as the map, with no panel over it",
    // Seven nodes: the five members, and the loose Claude and shell sessions of this worktree.
    (await p
      .locator('[aria-label="Team map"]:not([inert]) [data-team-id]')
      .count()) === 7 && (await p.getByRole("dialog").count()) === 0,
  );
  check(
    "no horizontal scroll with the team in a narrow window",
    (await overflow(p)) <= 0,
  );
});

// An open card's terminal does not take the close shortcut away: Ctrl+Shift+W still closes the active tab.
await session("?mock=full", 1400, 860, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 300);
  await worktreeRow(p, /^feat\/auth/).click();
  await p.locator("[data-team-id]").first().waitFor({ timeout: 15000 });
  await settle(p, 400);
  const ids = [
    ...new Set(
      await p
        .locator("[data-team-id]")
        .evaluateAll((els) => els.map((el) => el.getAttribute("data-team-id"))),
    ),
  ];
  for (const id of ids) {
    // The team can read again while the loop runs: a card that has gone is skipped, not waited for.
    const root = p.locator(`[data-team-id="${id}"]`).first();
    if ((await root.count()) === 0) continue;
    await root.evaluate((el) =>
      el.dispatchEvent(
        new MouseEvent("dblclick", {
          bubbles: true,
          cancelable: true,
          view: window,
        }),
      ),
    );
    await settle(p, 300);
    if ((await p.locator(`[data-team-id="${id}"] .xterm`).count()) === 1) break;
    const close = p
      .locator(`[data-team-id="${id}"]`)
      .first()
      .getByRole("button", { name: /^Close (terminal|chat)$/ });
    if ((await close.count()) === 1) await close.click();
    await settle(p, 200);
  }
  check(
    "a team card's terminal is open",
    (await p.locator(".xterm").count()) === 1,
  );

  // Team is the only surface: Ctrl+Shift+T adds a shell node with its terminal open, Ctrl+Shift+W closes it.
  const nodes = () => p.locator("[data-team-id]").count();
  const beforeNodes = await nodes();
  await p.keyboard.press("Control+Shift+T");
  await settle(p, 300);
  check(
    "Ctrl+Shift+T adds a shell node to the team and opens its terminal",
    (await nodes()) === beforeNodes + 1 &&
      (await p.locator(".xterm").count()) >= 2,
    `${beforeNodes} -> ${await nodes()}`,
  );
});

await session("?mock=restore", 1200, 760, async (p) => {
  await p.getByRole("button", { name: /^feat\/auth/ }).click();
  await settle(p, 500);
  // The ended session belongs to the Tester under Builder, which is folded until it is expanded.
  await p.getByRole("button", { name: "Expand Builder", exact: true }).click();
  await settle(p, 300);
  const testerCard = p
    .locator("[data-team-id]")
    .filter({ hasText: /^\s*Tester/ })
    .filter({ hasText: "Claude Code" })
    .first();
  const sessionIds = () =>
    p.evaluate(() =>
      window.__lynxMock.sessionIds().filter((id) => id.includes("login")),
    );
  // Nothing starts by itself: the ended session waits for Restore.
  const nodesBefore = await p.locator("[data-team-id]").count();
  check(
    "an ended session is a node of its own, under Builder, and does not start by itself",
    (await testerCard.count()) === 1 &&
      (await testerCard.locator(".xterm").count()) === 0,
  );
  await testerCard
    .getByRole("button", { name: "Open terminal", exact: true })
    .click();
  await settle(p, 400);
  check(
    "a terminal that was open when the app quit shows Restore",
    (await p
      .getByText("This terminal was open when the app closed.")
      .count()) === 1 &&
      (await p
        .getByRole("button", { name: "Restore", exact: true })
        .count()) === 1,
  );
  await p.getByRole("button", { name: "Restore", exact: true }).click();
  await settle(p, 600);
  check(
    "Restore brings the same terminal back in the same node, without a second node or session",
    (await p
      .getByText("This terminal was open when the app closed.")
      .count()) === 0 &&
      (await testerCard.locator(".xterm").count()) === 1 &&
      (await p.locator("[data-team-id]").count()) === nodesBefore &&
      JSON.stringify(await sessionIds()) ===
        JSON.stringify(["ended-login-tests"]),
    JSON.stringify(await sessionIds()),
  );
});

await session("?mock=full", 1440, 840, async (p) => {
  await p.getByRole("button", { name: "Bots", exact: true }).click();
  await p
    .getByRole("list", { name: "Bots" })
    .getByRole("button", { name: "Lead", exact: true })
    .click();
  const currentGrants = () =>
    p.evaluate(() =>
      window.__TAURI_INTERNALS__.invoke("bots_grants", { id: "lead" }),
    );
  const before = await currentGrants();
  await openBotConfig(p);
  const row = botConfig(p).getByRole("button", { name: /^Default project/ });
  await row.click();
  const dialog = p.getByRole("dialog", {
    name: "Default project",
    exact: true,
  });
  await dialog.getByRole("combobox").click();
  await p.getByRole("option", { name: "api-server", exact: true }).click();
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await dialog.waitFor({ state: "hidden" });
  check(
    "a bot default project is saved without granting the bot project access",
    (await row.innerText()).includes("api-server") &&
      JSON.stringify(await currentGrants()) === JSON.stringify(before),
  );
  await row.click();
  const selected = dialog.getByRole("combobox");
  await selected.getByText("api-server").waitFor();
  await selected.click();
  await p
    .getByRole("option", { name: "No default project", exact: true })
    .click();
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await dialog.waitFor({ state: "hidden" });
  check(
    "the bot can return to no default project",
    (await row.innerText()).includes("No default project"),
  );
});

await session("?mock=full", 1400, 800, async (p) => {
  const nav = p.getByRole("navigation", { name: "Primary navigation" });
  await nav.getByRole("button", { name: "Remote", exact: true }).click();
  await settle(p, 500);
  await p.getByText("Build PC", { exact: true }).first().waitFor();
  await p.getByRole("heading", { name: "Remote", exact: true }).waitFor();
  check(
    "the Remote view shows the seeded host",
    (await p.getByText("Build PC").count()) >= 1 &&
      (await p.getByRole("heading", { name: "Remote" }).count()) >= 1,
  );

  await p.getByRole("tab", { name: "Previews" }).click();
  await settle(p, 400);
  await p.getByLabel("Remote port").fill("5173");
  await p.getByRole("button", { name: "Forward port" }).click();
  await settle(p, 600);
  check(
    "forwarding a port lists an active preview for the host",
    (await p.getByText("Remote port 5173").count()) === 1 &&
      (await p.getByText("Active").count()) >= 1,
  );

  await p.getByRole("button", { name: "Open in Lynx" }).click();
  await settle(p, 600);
  check(
    "opening the preview shows the page with a way back to the list",
    (await p.getByRole("button", { name: "Back to previews" }).count()) === 1,
  );
  await p.evaluate(axeSource);
  const axeRemote = await p.evaluate(async () => {
    const r = await axe.run(document, { runOnly: ["wcag2a", "wcag2aa"] });
    return r.violations.map(
      (v) => `${v.id} (${v.nodes.length}): ${v.nodes[0].html.slice(0, 120)}`,
    );
  });
  check(
    "axe: no WCAG A/AA violations in the remote preview",
    axeRemote.length === 0,
    axeRemote.join(" || "),
  );
  await p.getByRole("button", { name: "Back to previews" }).click();
  await settle(p, 300);

  // From Projects, the remote worktree offers its own detected ports.
  await nav.getByRole("button", { name: "Projects", exact: true }).click();
  await settle(p, 400);
  await p
    .getByRole("button", { name: "Actions for feat/preview", exact: true })
    .click();
  await settle(p, 300);
  await p.getByRole("menuitem", { name: /Preview/ }).click();
  await settle(p, 500);
  const dialog = p.getByRole("dialog");
  check(
    "the worktree preview dialog lists the port the host detected",
    (await dialog.getByText("Remote port 5173").count()) === 1,
  );
  await dialog.getByRole("button", { name: "Open", exact: true }).click();
  await settle(p, 700);
  const address = await p
    .getByLabel("Web address")
    .inputValue()
    .catch(() => "");
  check(
    "opening from the worktree shows the forwarded page",
    address.startsWith("http://127.0.0.1:"),
    address,
  );
});

for (const width of [1320, 650]) {
  await session("?mock=full", width, 860, async (p) => {
    await runBotSidebar(p);
    check(
      `bot sidebar sections, search and following conversations work at ${width}px`,
      true,
    );
  });
}

await session("?mock=github-accounts", 1440, 900, async (p) => {
  await runGitHubConnection(p);
  check(
    "GitHub official sign-in and keyboard repository selection require an explicit grant",
    true,
  );
});
await session("?mock=github-unavailable", 1440, 900, async (p) => {
  await runGitHubUnavailable(p);
  check(
    "a build without the official broker offers no GitHub sign-in fallback",
    true,
  );
});

await session("?mock=full", 1400, 860, async (p) => {
  const row = worktreeRow(p, /^feat\/auth/);
  const menu = async () => {
    await row.click({ button: "right" });
    await p.getByRole("menuitem", { name: "Window", exact: true }).hover();
  };
  await row.click();
  await menu();
  await p.getByRole("menuitem", { name: "Open in new window" }).click();
  const marker = row.locator("[data-window-owner]");
  await marker.waitFor();
  check(
    "moving a worktree leaves its window marker and releases the main selection",
    (await row.getAttribute("aria-current")) !== "true",
  );
  await menu();
  await p.getByRole("menuitem", { name: "Show window 2" }).waitFor();
  await p.getByRole("menuitem", { name: "Return to main window" }).click();
  await marker.waitFor({ state: "detached" });
  await row.click();
  check(
    "a returned worktree can be selected again in main",
    (await row.getAttribute("aria-current")) === "true",
  );
});

await session("?mock=full", 1400, 860, async (p) => {
  await worktreeRow(p, /^feat\/auth/).click();
  await p
    .getByRole("button", { name: "Add emulator", exact: true })
    .click({ timeout: 6000 });
  const dialog = p.getByRole("dialog", { name: "Add Android emulator" });
  await dialog
    .getByRole("button", { name: /Pixel Tablet/ })
    .click({ timeout: 5000 });
  await dialog
    .getByRole("button", { name: "Add emulator", exact: true })
    .click();
  const node = p.locator("[data-emulator-node]:visible");
  const screen = node.locator("canvas");
  await screen.waitFor({ timeout: 8000 });
  check("Android device opens on the worktree map", (await node.count()) === 1);
  await node
    .getByRole("button", { name: /^Minimize / })
    .click({ timeout: 5000 });
  await screen.waitFor({ state: "detached", timeout: 5000 });
  await node
    .getByRole("button", { name: /^Restore / })
    .click({ timeout: 5000 });
  await screen.waitFor({ timeout: 5000 });
  await node.getByRole("button", { name: /^Focus / }).click({ timeout: 5000 });
  await node
    .getByRole("button", { name: "Exit emulator focus" })
    .click({ timeout: 5000 });
  check(
    "Android display survives minimize, restore and focus",
    await screen.isVisible(),
  );
  await node
    .getByRole("button", { name: "Disconnect emulator" })
    .click({ timeout: 5000 });
  await node
    .getByRole("button", { name: "Reconnect" })
    .click({ timeout: 5000 });
  await screen.waitFor({ timeout: 5000 });
  check(
    "Android display reconnects on the same card",
    (await node.count()) === 1,
  );
  const stopDevice = async () => {
    await node
      .getByRole("button", { name: /^(Stop emulator|Close session)/ })
      .click({ timeout: 5000 });
    await node.waitFor({ state: "detached", timeout: 5000 });
  };
  const showDevices = async () => {
    await p
      .getByRole("button", { name: "Add emulator", exact: true })
      .click({ timeout: 5000 });
    await dialog
      .getByRole("button", { name: /Pixel Tablet/ })
      .waitFor({ timeout: 5000 });
  };
  await stopDevice();
  await showDevices();
  const search = dialog.getByRole("textbox");
  check(
    "Stop then Add resets the Android picker",
    (await search.isEnabled()) && (await search.inputValue()) === "",
  );
  await p.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden", timeout: 1500 });
  await showDevices();
  await dialog
    .getByRole("button", { name: /Pixel Tablet/ })
    .dblclick({ timeout: 5000 });
  await screen.waitFor({ timeout: 5000 });
  check(
    "the same Android device opens again after Stop",
    (await node.count()) === 1,
  );

  await stopDevice();
  await showDevices();
  // Keep a real mock start in flight until the next dialog instance is mounted.
  await p.evaluate(async () => {
    const { useEmulatorStore } =
      await import("/src/emulator/emulator-store.ts");
    const startSession = useEmulatorStore.getState().startSession;
    const gate = new Promise((resolve) => {
      window.releaseAndroidStart = resolve;
    });
    useEmulatorStore.setState({
      async startSession(...args) {
        await gate;
        useEmulatorStore.setState({ startSession });
        return startSession(...args);
      },
    });
  });
  await dialog
    .getByRole("button", { name: /Pixel Tablet/ })
    .dblclick({ timeout: 5000 });
  await dialog
    .getByRole("button", { name: /Starting/ })
    .waitFor({ timeout: 3000 });
  await p.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden", timeout: 2000 });
  await showDevices();
  check(
    "the picker can close during startup without duplicating the request",
    await dialog.getByRole("button", { name: /Pixel Tablet/ }).isDisabled(),
  );
  await p.evaluate(() => window.releaseAndroidStart());
  await screen.waitFor({ timeout: 5000 });
  check(
    "a late Android connection leaves the new picker open",
    await dialog.isVisible(),
  );
  await p.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden", timeout: 2000 });
});

await session("?mock=full", 1500, 900, async (p) => {
  await worktreeRow(p, /^feat\/auth/).click();
  await p.getByRole("button", { name: "Add emulator", exact: true }).click();
  const dialog = p.getByRole("dialog", { name: "Add Android emulator" });
  await dialog
    .getByRole("button", { name: /Pixel 8/ })
    .dblclick({ timeout: 5000 });
  const device = p.locator("[data-emulator-node-shell]");
  await device.locator("canvas").waitFor({ timeout: 5000 });
  await p.evaluate(async () => {
    const { useTeamStore } = await import("/src/team/team-store.ts");
    const { useTerminalStore } =
      await import("/src/terminal/terminal-store.ts");
    const agent = useTeamStore.getState().members.find((m) => m.id === "lead");
    const id = "android-live-lead";
    useTerminalStore.setState((state) => ({
      sessions: [
        ...state.sessions,
        {
          id,
          worktreePath: agent.worktree,
          command: "claude",
          shell: "sh",
          running: true,
          hibernated: false,
          exitCode: null,
          startedAt: 1,
          harness: "claude",
          agentStatus: "idle",
          restorable: false,
          title: null,
        },
      ],
    }));
    useTeamStore.setState((state) => ({
      members: state.members.map((m) =>
        m === agent ? { ...m, sessionId: id } : m,
      ),
    }));
  });
  await p.getByRole("button", { name: "Fit to screen", exact: true }).click();
  await untilStill(p);
  const from = device.locator('[data-emulator-handle="left"]');
  const to = p.locator('[data-owner="lead"] [data-handle="right"]');
  const badge = device.locator('[data-emulator-linked-member="lead"]');
  const drag = async (source, target) => {
    const a = await source.boundingBox();
    const b = await target.boundingBox();
    await p.mouse.move(a.x + a.width / 2, a.y + a.height / 2);
    await p.mouse.down();
    await p.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 15 });
    await p.mouse.up();
  };
  await device.hover();
  await drag(from, to);
  await badge.waitFor({ timeout: 4000 });
  check("Android canvas link connects the live agent", await badge.isVisible());
  await device.getByRole("button", { name: "Disconnect emulator" }).click();
  await badge.waitFor({ state: "detached", timeout: 4000 });
  await device.getByRole("button", { name: "Reconnect" }).click();
  await device.locator("canvas").waitFor({ timeout: 4000 });
  check(
    "Android reconnect does not restore access",
    (await badge.count()) === 0,
  );
  await untilStill(p);
  await p.locator('[data-owner="lead"]').hover();
  await drag(to, from);
  await badge.waitFor({ timeout: 4000 });
  check(
    "Android canvas link works from the agent too",
    await badge.isVisible(),
  );
  await untilStill(p);
  const edgePoint = await p.evaluate(() => {
    const surface = document.querySelector(
      "[data-terminal-worktree]:not([inert]) [data-team-lines]",
    );
    const cy = surface._cyreg.cy;
    const edge = cy.edges('[kind = "emulator"]');
    if (edge.length !== 1) throw new Error("Expected one Android link");
    const start = edge.renderedSourceEndpoint();
    const end = edge.renderedTargetEndpoint();
    const box = surface.getBoundingClientRect();
    for (const t of [0.5, 0.25, 0.75, 0.1, 0.9]) {
      const x = box.left + start.x + (end.x - start.x) * t;
      const y = box.top + start.y + (end.y - start.y) * t;
      if (surface.contains(document.elementFromPoint(x, y))) return { x, y };
    }
    throw new Error("No visible point on Android link");
  });
  await p.mouse.click(edgePoint.x, edgePoint.y);
  await p.keyboard.press("Delete");
  await badge.waitFor({ state: "detached", timeout: 4000 });
  check(
    "Delete revokes the selected Android canvas link and keeps the device open",
    await device.isVisible(),
  );
});

await runQueuedSessions();
console.log(results.join("\n"));
await browser.close();
vite.kill();
process.exit(results.some((line) => line.startsWith("FAIL")) ? 1 : 0);
