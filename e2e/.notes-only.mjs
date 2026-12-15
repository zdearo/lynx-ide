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
  console.log(
    "NOTE_GRAPHS",
    JSON.stringify(
      await p.evaluate(() =>
        Array.from(document.querySelectorAll("[data-team-lines]")).map((el) => {
          const r = el.getBoundingClientRect();
          const cy = el._cyreg?.cy;
          return {
            rect: [r.x, r.y, r.width, r.height],
            visible: getComputedStyle(el).display !== "none",
            nodes: cy?.nodes().map((n) => n.id()),
            edges: cy?.edges().map((e) => e.id()),
          };
        }),
      ),
    ),
  );
  await p.waitForFunction(() => {
    const surface = document.querySelector("[data-team-lines]");
    const edge = surface?._cyreg?.cy.getElementById("note:Review notes->lead");
    return edge?.nonempty();
  });
  check(
    "the note link starts at the centre of its handle",
    await handle.evaluate((element) => {
      const surface = document.querySelector("[data-team-lines]");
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
    const surface = document.querySelector("[data-team-lines]");
    return surface?._cyreg?.cy
      .getElementById("note:Review notes->reviewer")
      .nonempty();
  });
  await settle(p, 300);
  const detour = await p.evaluate(() => {
    const surface = document.querySelector("[data-team-lines]");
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
    const surface = document.querySelector("[data-team-lines]");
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
  await sidebar
    .getByRole("textbox", { name: "Note Review notes" })
    .fill("Review the empty state too.");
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
  const draft = sidebar.getByRole("textbox", { name: "Note Review notes" });
  await draft.fill("Keep my draft.");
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

await runQueuedSessions();
console.log(results.join("\n"));
await browser.close();
vite.kill();
process.exit(results.some((line) => line.startsWith("FAIL")) ? 1 : 0);
