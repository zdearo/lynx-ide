/**
 * E3: checks of ui-smoke.mjs ported area by area to the real app (embedded frontend, real backend, real git).
 * Each check keeps the name it has in ui-smoke.mjs; `diff:` notes say where the real app cannot give the same input.
 * Build first: `bun run tauri build --debug --no-bundle`. Run: `bun run e2e:parity`.
 */
import { createRequire } from "node:module";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { startIsolatedApp } from "./isolated-app.mjs";
import { addApiServer } from "./fixtures.mjs";
import { sleep } from "./webdriver-client.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const application =
  process.env.LYNX_E2E_APP ??
  join(root, "src-tauri", "target", "debug", "lynx-ide");
if (!existsSync(application)) {
  console.error(`App not built: ${application}`);
  process.exit(2);
}
const axeSource = readFileSync(
  createRequire(import.meta.url).resolve("axe-core/axe.min.js"),
  "utf8",
);

const results = [];
const check = (name, ok, detail = "") => {
  results.push(ok);
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}${ok ? "" : "  -> " + detail}`);
};

const app = await startIsolatedApp({ application });
const { session: s, dirs } = app;
console.log(`PASS  isolation: ${app.proof.logLine}`);

const settle = (ms = 300) => sleep(ms);
const dialogOpen = () => s.count("[role=dialog]");
const selected = (name) =>
  s.run(
    `return [...document.querySelectorAll('button')].find((b) => /^${name}/.test((b.getAttribute('aria-label') ?? b.textContent).trim()))?.getAttribute('aria-current')`,
  );

try {
  await addApiServer(s, dirs.root);

  // ---- ui-smoke 549: the main screen ----
  await settle(500);
  const mainAxe = await s.axe(axeSource);
  check(
    "axe: no WCAG A/AA violations on the main screen",
    mainAxe.length === 0,
    mainAxe.join(" || "),
  );

  // ---- ui-smoke 565: primary bar and the settings modal ----
  const nav = 'nav[aria-label="Primary navigation"]';
  const projectsButton = () =>
    s.run(
      `return document.querySelector('${nav} button[aria-label="Projects"]')?.getAttribute('aria-pressed')`,
    );
  const panels = () => s.count('aside[aria-label="Projects"]');
  check(
    "the primary bar shows Projects as pressed with its panel open",
    (await projectsButton()) === "true" && (await panels()) === 1,
  );
  await s.click(await s.find(`${nav} button`, /^Projects$/));
  await settle(200);
  check(
    "clicking the active view hides the side panel and keeps the primary bar",
    (await panels()) === 0 &&
      (await s.count(nav)) === 1 &&
      (await projectsButton()) === "false",
  );
  await s.click(await s.find(`${nav} button`, /^Projects$/));
  await settle(200);
  check("clicking it again brings the panel back", (await panels()) === 1);
  await s.press("Control+Shift+B");
  await settle(200);
  check(
    "the sidebar shortcut hides the panel but not the primary bar",
    (await panels()) === 0 && (await s.count(nav)) === 1,
  );
  await s.press("Control+Shift+B");
  await settle(200);
  const bar = await s.box(nav);
  check(
    "the primary bar is a narrow strip at the far left",
    bar !== null && bar.x === 0 && bar.width < 56,
    JSON.stringify(bar),
  );
  const settingsBox = await s.run(
    `const r = document.querySelector('${nav} button[aria-label="Settings"]')?.getBoundingClientRect(); return r && { y: r.y }`,
  );
  const projectsBox = await s.run(
    `const r = document.querySelector('${nav} button[aria-label="Projects"]')?.getBoundingClientRect(); return r && { y: r.y }`,
  );
  const win = await s.run(
    "return { w: window.innerWidth, h: window.innerHeight }",
  );
  // diff: the mock window is 1200x760; the real one has its own size, so the gap is relative to the window height.
  check(
    "settings sits at the bottom of the bar, below the views",
    settingsBox !== null &&
      projectsBox !== null &&
      settingsBox.y > projectsBox.y + win.h * 0.4,
    `${settingsBox?.y} vs ${projectsBox?.y} (window ${win.h})`,
  );
  await s.click(await s.find(`${nav} button`, /^Settings$/));
  await settle(400);
  const dialog = await s.box("[role=dialog]");
  // diff: the mock checks 800..960 x 600..704 centered on 1200x760; here the size bounds are the same, the center is the window's.
  check(
    "settings opens as a large centered modal with margin around it",
    dialog !== null &&
      dialog.width >= 800 &&
      dialog.width <= 960 &&
      dialog.height >= 600 &&
      dialog.x >= 32 &&
      dialog.y >= 32 &&
      Math.abs(dialog.x + dialog.width / 2 - win.w / 2) < 2 &&
      Math.abs(dialog.y + dialog.height / 2 - win.h / 2) < 2,
    JSON.stringify({ dialog, win }),
  );
  const settingsAxe = await s.axe(axeSource);
  check(
    "axe: no WCAG A/AA violations with settings open",
    settingsAxe.length === 0,
    settingsAxe.join(" || "),
  );
  await s.press("Escape");
  await settle(300);
  check("Escape closes settings", (await dialogOpen()) === 0);
  await s.press("Control+Comma");
  await settle(300);
  check("Ctrl+, opens settings", (await dialogOpen()) === 1);
  await s.clickButton(/^Close settings$/);
  await settle(300);
  check("the close button closes settings", (await dialogOpen()) === 0);

  // ---- ui-smoke 442: the terminal fits its card ----
  await s.clickButton(/^feat\/auth/);
  await settle(500);
  await s.press("Control+Shift+T");
  await s.waitFor(() => s.count(".xterm"), 15000, "a shell terminal");
  await settle(1200);
  const fit = await s.run(`
    const xterm = document.querySelector('.xterm');
    const screen = document.querySelector('.xterm-screen');
    if (!xterm || !screen) return null;
    const sc = screen.getBoundingClientRect();
    let minBottom = Infinity, minRight = Infinity;
    for (let el = xterm.parentElement; el && el.tagName !== 'MAIN'; el = el.parentElement) {
      const r = el.getBoundingClientRect(); const cs = getComputedStyle(el);
      minBottom = Math.min(minBottom, r.bottom - parseFloat(cs.paddingBottom) - parseFloat(cs.borderBottomWidth));
      minRight = Math.min(minRight, r.right - parseFloat(cs.paddingRight) - parseFloat(cs.borderRightWidth));
    }
    return { bottomGap: minBottom - sc.bottom, rightGap: minRight - sc.right, leftover: minBottom - sc.bottom };`);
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
  check(
    "the last line of output is fully inside the terminal",
    await s.run(`
      const screen = [...document.querySelectorAll('.xterm-screen')].find((el) => el.offsetParent !== null);
      const holder = screen?.closest('.xterm')?.parentElement;
      return !!screen && !!holder && screen.getBoundingClientRect().bottom <= holder.getBoundingClientRect().bottom + 0.5;`),
  );
  check(
    "the scrollbar gutter is empty: the xterm overview ruler draws no edge line",
    await s.run(`
      const ruler = document.querySelector('.xterm-decoration-overview-ruler');
      return !ruler || getComputedStyle(ruler).display === 'none';`),
  );
  const fonts = await s.run(`
    const loaded = [...document.fonts].filter((f) => f.status === 'loaded').map((f) => f.family.replaceAll('"', ''));
    return { text: document.fonts.check('13px "JetBrains Mono"'), loaded };`);
  check(
    "the bundled text font is loaded",
    fonts.text && fonts.loaded.some((f) => f.includes("JetBrains Mono")),
    JSON.stringify(fonts),
  );
  // diff: the mock paints icons by itself; a real shell in an empty HOME prints none, so the test prints one.
  await s.type("echo \ue0b0 \ue0a0 \uf07c");
  await s.press("Enter");
  await settle(1500);
  check(
    "the Nerd Font symbols load when an icon appears",
    await s.run(
      `return [...document.fonts].some((f) => f.family.includes('Symbols Nerd Font Mono') && f.status === 'loaded')`,
    ),
    await s.run(
      `return JSON.stringify([...document.fonts].filter((f) => f.family.includes('Symbols')).map((f) => f.status)) + ' focus=' + (document.activeElement?.className ?? '')`,
    ),
  );
  check(
    "selecting a worktree selects it",
    (await selected("feat\\/auth")) === "true",
  );

  // ---- ui-smoke 850: terminal and worktree settings ----
  // diff: editConfigFile(patch) of the mock is the real file edit: the app's watcher reads config.json within ~1 s.
  const configFile = join(dirs.lynxHome, "config.json");
  const editConfig = async (terminal) => {
    writeFileSync(configFile, JSON.stringify({ terminal }));
    await settle(2200);
  };
  const click = async (selector, pattern) =>
    s.click(
      await s.waitFor(() => s.find(selector, pattern), 5000, `${selector}`),
    );
  const clickId = async (id) =>
    s.click(
      await s.waitFor(
        async () =>
          (await s.run(
            `return document.getElementById(${JSON.stringify(id)})?.getClientRects().length > 0`,
          ))
            ? s.find(`#${id}`, /[\s\S]*/)
            : null,
        5000,
        `#${id}`,
      ),
    );
  const text = (id) =>
    s.run(
      `return (document.getElementById(${JSON.stringify(id)})?.textContent ?? '').trim()`,
    );
  const attr = (id, name) =>
    s.run(
      `return document.getElementById(${JSON.stringify(id)})?.getAttribute(${JSON.stringify(name)})`,
    );
  const fill = async (id, value) => {
    await s.run(
      `const el = document.getElementById(arguments[0]); el.focus(); el.select();`,
      id,
    );
    await s.type(value);
  };
  const option = (name) => click("[role=option]", new RegExp(`^${name}$`));
  const termFont = () =>
    s.run(`const host = [...document.querySelectorAll('[data-terminal-font-size]')].find((el) => el.offsetParent !== null);
      return host ? { size: host.dataset.terminalFontSize + 'px', family: host.dataset.terminalFontFamily } : null;`);
  const alerts = (pattern) => s.count("[role=alert]", pattern);
  const disabled = (label) =>
    s.run(
      `return [...document.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === arguments[0])?.disabled`,
      label,
    );

  await s.press("Control+Comma");
  await s.waitFor(() => s.count("[role=tab]", /^Text$/), 5000, "settings");
  check(
    "the terminal settings are split into Text, Appearance and Behavior tabs",
    (await s.count("[role=tab]", /^Text$/)) === 1 &&
      (await s.count("[role=tab]", /^Appearance$/)) === 1 &&
      (await s.count("[role=tab]", /^Behavior$/)) === 1,
  );
  check(
    "settings lists the sections and starts on Terminal",
    (await s.run(
      `return [...document.querySelectorAll('[role=tab]')].find((t) => t.textContent.trim() === 'Terminal')?.getAttribute('aria-selected')`,
    )) === "true" && (await s.count("[role=tab]", /^Worktrees$/)) === 1,
  );
  check(
    "the font size shows the default",
    (await text("terminal-font-size")) === "13",
  );
  check(
    "the terminal uses the default font size",
    (await termFont())?.size === "13px",
    JSON.stringify(await termFont()),
  );
  await s.clickButton(/^Increase$/);
  await settle(700);
  check(
    "a step up saves the size and restyles the open terminal",
    (await text("terminal-font-size")) === "14" &&
      (await termFont())?.size === "14px",
    `${await text("terminal-font-size")} ${JSON.stringify(await termFont())}`,
  );
  check(
    "a changed setting offers a reset",
    (await s.count("button", /^Reset to default$/)) === 1,
  );
  await s.clickButton(/^Reset to default$/);
  await settle(700);
  check(
    "reset returns the size to the default",
    (await text("terminal-font-size")) === "13" &&
      (await termFont())?.size === "13px",
  );
  await editConfig({ fontSize: 32 });
  check(
    "the larger button stops at the maximum",
    (await disabled("Increase")) === true,
  );
  await editConfig({ fontSize: 8 });
  check(
    "the smaller button stops at the minimum",
    (await disabled("Decrease")) === true,
  );
  await editConfig({ fontSize: 20 });
  check(
    "an edit made in the file shows up in the stepper and the terminal",
    (await text("terminal-font-size")) === "20" &&
      (await termFont())?.size === "20px",
    `${await text("terminal-font-size")} ${JSON.stringify(await termFont())}`,
  );
  await clickId("terminal-font-family");
  await option("Fira Code");
  await settle(700);
  const withFamily = await termFont();
  check(
    "a preset font goes first, before the bundled ones",
    withFamily !== null &&
      withFamily.family.includes("Fira Code") &&
      withFamily.family.indexOf("Fira Code") <
        withFamily.family.indexOf("JetBrains Mono"),
    JSON.stringify(withFamily),
  );
  await clickId("terminal-font-family");
  await option("Custom…");
  await settle(300);
  const fontBox = `[aria-label="Font"]`;
  check(
    "Custom opens a box for a font list",
    (await s.count(`input${fontBox}`)) === 1,
  );
  await s.click(await s.find(`input${fontBox}`, /[\s\S]*/));
  await s.run(
    `const el = document.querySelector('input[aria-label="Font"]'); el.focus(); el.select();`,
  );
  await s.type("Bad; color: red");
  await s.press("Enter");
  await settle(400);
  check(
    "a font list that tries to inject CSS is refused",
    (await alerts(/comma-separated/)) === 1,
  );
  await s.run(
    `const el = document.querySelector('input[aria-label="Font"]'); el.focus(); el.select();`,
  );
  await s.type("Hack, monospace");
  await s.press("Enter");
  await settle(700);
  check(
    "a typed font list is saved and goes first",
    (await termFont())?.family.includes("Hack") === true &&
      (await alerts()) === 0,
  );
  await clickId("terminal-font-family");
  await click("[role=option]", /JetBrains Mono/);
  await settle(500);
  check(
    "choosing the bundled font puts the default back",
    !((await termFont())?.family ?? "").includes("Hack"),
  );

  await click("[role=tab]", /^Appearance$/);
  const frameColour = () =>
    s.run(`const visible = [...document.querySelectorAll('.xterm')].find((x) => x.offsetParent !== null);
      const frame = visible?.closest('[data-terminal-font-family]')?.parentElement;
      return frame ? getComputedStyle(frame).backgroundColor : null;`);
  const pick = async (id, name) => {
    await clickId(id);
    await option(name);
    await settle(500);
  };
  await pick("terminal-color-scheme", "Light");
  check(
    "a theme repaints the terminal background",
    (await frameColour()) === "rgb(250, 250, 250)",
    String(await frameColour()),
  );
  check(
    "the text colours follow the theme until another theme is picked",
    (await text("terminal-text-colours")).includes("Same as the theme"),
  );
  await pick("terminal-text-colours", "Nord");
  check(
    "the text colours can come from another theme",
    (await text("terminal-text-colours")).includes("Nord"),
  );
  check(
    "the background stays the chosen theme's when the text borrows another",
    (await frameColour()) === "rgb(250, 250, 250)",
    String(await frameColour()),
  );
  await pick("terminal-color-scheme", "Dracula");
  check(
    "changing the theme changes the background and keeps the borrowed text",
    (await frameColour()) === "rgb(40, 42, 54)" &&
      (await text("terminal-text-colours")).includes("Nord"),
    String(await frameColour()),
  );
  await pick("terminal-text-colours", "Same as the theme");
  check(
    "same as the theme brings the text colours back to the theme's",
    (await text("terminal-text-colours")).includes("Same as the theme") &&
      (await alerts()) === 0,
  );
  const axeWithoutTerminal = async () => {
    await s.run(axeSource);
    await s.run(`window.__axe = null; axe.run({ exclude: ['.xterm'] }, { runOnly: ['wcag2a', 'wcag2aa'] }).then((r) => {
      window.__axe = r.violations.map((v) => v.id + ' (' + v.nodes.length + '): ' + v.nodes[0].html.slice(0, 140)); });`);
    return s.waitFor(() => s.run("return window.__axe"), 20000, "axe");
  };
  const appearanceAxe = await axeWithoutTerminal();
  check(
    "axe: no WCAG A/AA violations on the appearance tab",
    appearanceAxe.length === 0,
    appearanceAxe.join(" || "),
  );

  await click("[role=tab]", /^Behavior$/);
  await clickId("terminal-shell");
  // diff: the mock offers /bin/zsh; the real list is /etc/shells of this machine, so the check takes whatever it offers.
  const shells = await s.count("[role=option]");
  check(
    "the shell list offers the shells found on the machine",
    shells >= 1,
    String(shells),
  );
  const firstShell = await s.run(
    `return document.querySelector('[role=option]').textContent.trim()`,
  );
  await click(
    "[role=option]",
    new RegExp(firstShell.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")),
  );
  await settle(500);
  check(
    "the chosen shell is shown and saved without an error",
    (await text("terminal-shell")).includes(firstShell) &&
      (await alerts()) === 0,
    firstShell,
  );

  await click("[role=tab]", /^Text$/);
  await clickId("terminal-scrollback");
  await click("[role=option]", /^10\D?000$/);
  await settle(500);
  check(
    "scrollback is picked from a list of sizes",
    /^10\D?000$/.test(await text("terminal-scrollback")),
  );

  await click("[role=tab]", /^Behavior$/);
  check(
    "switches start off",
    (await attr("terminal-copy-on-select", "aria-checked")) === "false",
  );
  await clickId("terminal-copy-on-select");
  await settle(400);
  check(
    "a switch turns on and saves",
    (await attr("terminal-copy-on-select", "aria-checked")) === "true",
  );
  check(
    "Option as Meta is only offered on macOS",
    (await s.count("#terminal-option-as-meta")) === 0,
  );
  check(
    "the bell flashes the terminal by default",
    /Flash/.test(await text("terminal-bell")),
  );
  await clickId("terminal-bell");
  await option("Nothing");
  await settle(400);
  check(
    "the bell can be set to nothing",
    /Nothing/.test(await text("terminal-bell")),
  );

  await editConfig({ fontSize: 13, bell: "none" });
  await click("[role=tab]", /^Worktrees$/);
  const dir = "worktrees-directory";
  await fill(dir, "relative/path");
  await s.run(`document.getElementById('${dir}').blur()`);
  await settle(400);
  check(
    "a relative worktrees folder is refused",
    (await alerts(/absolute path/)) === 1,
  );
  await fill(dir, "~/trees");
  await s.run(`document.getElementById('${dir}').blur()`);
  await settle(400);
  check("a home-relative worktrees folder is accepted", (await alerts()) === 0);
  await click("[role=tab]", /^Terminal$/);
  await click("[role=tab]", /^Worktrees$/);
  check(
    "the saved folder is still there after switching sections",
    (await s.run(`return document.getElementById('${dir}').value`)) ===
      "~/trees",
  );
  // diff: not ported — "Choose folder" opens a native dialog and "Open config file" launches the desktop opener;
  // the mock answers both, a real run would leave a dialog or a program open.
  check(
    "the footer shows the config file path",
    await s.run(
      `return document.body.textContent.includes(arguments[0])`,
      configFile,
    ),
    configFile,
  );
  const configAxe = await axeWithoutTerminal();
  check(
    "axe: no WCAG A/AA violations on the settings fields",
    configAxe.length === 0,
    configAxe.join(" || "),
  );
} catch (error) {
  check(
    "script ran to the end",
    false,
    String(error.stack ?? error).slice(0, 400),
  );
} finally {
  const touched = await app.stop();
  check(
    "the real ~/.lynx, ~/.lynx-dev and ~/.local/share/dev.* were not written",
    touched.length === 0,
    touched.join(", "),
  );
}
const passed = results.filter(Boolean).length;
console.log(`\n${passed}/${results.length} checks passed`);
process.exit(passed === results.length ? 0 : 1);
