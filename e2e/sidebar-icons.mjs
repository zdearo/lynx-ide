// The real sidebar and dialog in Chromium, with the IPC boundary mocked.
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
const port = process.env.SIDEBAR_ICONS_E2E_PORT ?? "1472";
const base = `http://127.0.0.1:${port}`;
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
    if (
      await fetch(base).then(
        (r) => r.ok,
        () => false,
      )
    )
      break;
    assert.ok(attempt < 70, "Vite did not start");
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  browser = await chromium.launch({
    executablePath: chrome,
    args: ["--no-sandbox"],
    headless: true,
  });
  const page = await browser.newPage({
    viewport: { width: 1400, height: 900 },
    colorScheme: "dark",
  });
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const byRole = (role, name) => page.getByRole(role, { name, exact: true });
  const button = (name) => byRole("button", name);
  const dialog = byRole("dialog", "Change icon");
  const file = dialog.locator('input[type="file"]');
  const preview = dialog.getByRole("img", { name: "Square preview" });
  const project = page.locator('[data-project-id="r1"]');
  const host = page.getByRole("button", { name: /^Build desktop\b/ });
  const sample = async (name, format, landscape = false, size = null) => {
    const data = await page.evaluate(
      ({ format, landscape, size }) => {
        const canvas = document.createElement("canvas");
        [canvas.width, canvas.height] =
          size ?? (landscape ? [300, 180] : [180, 180]);
        const ctx = canvas.getContext("2d");
        ctx.fillStyle = landscape ? "#703bbc" : "#099980";
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        ctx.fillStyle = "#f0d573";
        ctx.fillRect(canvas.width / 2 - 46, 44, 92, 92);
        return canvas.toDataURL(format).split(",")[1];
      },
      { format, landscape, size },
    );
    return { name, mimeType: format, buffer: Buffer.from(data, "base64") };
  };
  const open = async (menu) => {
    await button(menu).click();
    await byRole("menuitem", "Change icon…").click();
    await dialog.waitFor();
  };
  const assertSize = async (context) => {
    const image = context.locator("img");
    await image.waitFor();
    await page.waitForFunction(
      (node) => node.complete && node.naturalWidth > 0,
      await image.elementHandle(),
    );
    assert.deepEqual(
      await image.evaluate((el) => [el.naturalWidth, el.naturalHeight]),
      [96, 96],
    );
    const frame = await image.evaluate((el) => {
      const container = el.closest("[data-sidebar-icon]");
      const shape = getComputedStyle(container);
      const outline = getComputedStyle(container, "::after");
      return {
        width: parseFloat(shape.width),
        height: parseFloat(shape.height),
        radius: parseFloat(shape.borderTopLeftRadius),
        outline: outline.borderTopWidth,
        clipped: shape.overflow === "hidden",
      };
    });
    assert.equal(frame.width, frame.height, "icon frame is square");
    assert.equal(
      frame.radius * 16,
      frame.width * 3,
      "corners match the preview",
    );
    assert.equal(frame.outline, "1px");
    assert.ok(frame.clipped, "rounded corners clip the photograph");
    return image.getAttribute("src");
  };
  const shot = async (name) => {
    if (!process.env.SIDEBAR_ICONS_CAPTURE_DIR) return;
    mkdirSync(process.env.SIDEBAR_ICONS_CAPTURE_DIR, { recursive: true });
    await page.screenshot({
      path: join(process.env.SIDEBAR_ICONS_CAPTURE_DIR, name + ".png"),
    });
  };
  await page.goto(`${base}/?mock=full`);
  await project.waitFor();
  await page.evaluate(() => {
    const tauri = window.__TAURI_INTERNALS__;
    const invoke = tauri.invoke.bind(tauri);
    window.savedIcons = [];
    tauri.invoke = async (command, args, ...rest) => {
      if (command === "remote_hosts") {
        return [{ id: "desktop", label: "Build desktop", alias: "desktop" }];
      }
      if (command === "sidebar_icon_save") {
        if (window.rejectIcon)
          throw { kind: "changeRefused", message: "Could not save test icon" };
        window.savedIcons.push({
          kind: args.kind,
          id: args.id,
          removed: args.data === null,
        });
      }
      return invoke(command, args, ...rest);
    };
  });
  const landscape = await sample("wide.jpg", "image/jpeg", true);
  const square = await sample("square.webp", "image/webp");

  await open("Actions for lynx-ide");
  const maxWidth = await sample(
    "max-width.png",
    "image/png",
    false,
    [4096, 16],
  );
  const tooWide = await sample("too-wide.png", "image/png", false, [4097, 16]);
  assert.ok(tooWide.buffer.length < 5 * 1024 * 1024);
  await file.setInputFiles(tooWide);
  await page
    .getByRole("alert")
    .filter({ hasText: "4,096 pixels per side." })
    .waitFor();
  await file.setInputFiles(maxWidth);
  const maxWidthPreview = await assertSize(preview);
  await file.setInputFiles(landscape);
  await page.waitForFunction((previous) => {
    const src = document
      .querySelector('[aria-label="Square preview"] img')
      ?.getAttribute("src");
    return src && src !== previous;
  }, maxWidthPreview);
  const projectIcon = await assertSize(preview);
  assert.equal(
    await project.locator("img").count(),
    0,
    "preview is not a save",
  );
  await shot("01-project-icon-preview");
  await button("Save icon").click();
  await dialog.waitFor({ state: "hidden" });
  assert.equal(await assertSize(project), projectIcon);
  await shot("02-project-icon-sidebar");

  await open("Actions for lynx-ide");
  await file.setInputFiles(square);
  await page.waitForFunction((previous) => {
    const src = document
      .querySelector('[aria-label="Square preview"] img')
      ?.getAttribute("src");
    return src && src !== previous;
  }, projectIcon);
  await button("Cancel").click();
  await dialog.waitFor({ state: "hidden" });
  assert.equal(await assertSize(project), projectIcon);

  await button("Settings").click();
  await page.locator('[data-settings-section="machines"]').click();
  await button("List").click();
  await host.waitFor();
  await open("Machine actions");
  await file.setInputFiles({
    name: "spoof.png",
    mimeType: "image/png",
    buffer: Buffer.from("<svg/>"),
  });
  await page
    .getByRole("alert")
    .filter({ hasText: "Choose a PNG, JPG or WebP image." })
    .waitFor();
  await file.setInputFiles(square);
  const hostIcon = await assertSize(preview);
  assert.notEqual(hostIcon, projectIcon);
  await page.evaluate(() => {
    window.rejectIcon = true;
  });
  await button("Save icon").click();
  await page
    .getByRole("alert")
    .filter({ hasText: "Could not save test icon" })
    .waitFor();
  assert.equal(await host.locator("img").count(), 0);
  await page.evaluate(() => {
    window.rejectIcon = false;
  });
  await button("Save icon").click();
  await dialog.waitFor({ state: "hidden" });
  assert.equal(await assertSize(host), hostIcon);
  await shot("03-host-icon-sidebar");

  await page.keyboard.press("Escape");
  assert.equal(await assertSize(project), projectIcon);
  await button("Settings").click();
  await page.locator('[data-settings-section="machines"]').click();
  await button("List").click();
  assert.equal(await assertSize(host), hostIcon);
  await open("Machine actions");
  await button("Use default").click();
  await button("Save icon").click();
  await dialog.waitFor({ state: "hidden" });
  assert.equal(await host.locator("img").count(), 0);
  assert.deepEqual(await page.evaluate(() => window.savedIcons), [
    { kind: "project", id: "r1", removed: false },
    { kind: "host", id: "desktop", removed: false },
    { kind: "host", id: "desktop", removed: true },
  ]);
  assert.deepEqual(errors, []);
  console.log(
    "Square icon crop, upload, cancel, retry, restore, and scope isolation passed.",
  );
} finally {
  await browser?.close();
  server.kill();
}
