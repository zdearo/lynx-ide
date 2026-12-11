import assert from "node:assert/strict";

const button = (parent, name) =>
  parent.getByRole("button", { name, exact: true });
const list = (page, name) => page.getByRole("list", { name, exact: true });

export async function runBotSidebar(page, capture = () => {}) {
  // Seed older history without talking to a provider. All navigation and changes below use the UI.
  await page.waitForFunction(() => !!window.__TAURI_INTERNALS__?.invoke);
  await page.evaluate(async () => {
    for (const title of ["Roadmap", "Deploy", "Review", "Webhook", "Release"]) {
      const thread = await window.__TAURI_INTERNALS__.invoke(
        "bots_thread_create",
        { id: "lead" },
      );
      await window.__TAURI_INTERNALS__.invoke("bots_thread_rename", {
        id: "lead",
        thread: thread.id,
        title,
      });
    }
  });
  const drawer = page.locator('[data-slot="sheet-content"][data-side="left"]');
  async function openBots() {
    if (
      !(await button(page, "Collapse Bots").isVisible()) &&
      !(await button(page, "Expand Bots").isVisible())
    )
      await button(page, "Bots").click();
  }
  await openBots();
  await button(page, "Collapse Channels").click();
  await list(page, "Channels").waitFor({ state: "hidden" });
  await button(page, "Expand Channels").click();
  await list(page, "Channels").waitFor();

  const lead = button(list(page, "Bots"), "Lead");
  await lead.press("Enter");
  await drawer.waitFor({ state: "hidden" });
  await openBots(); // On a narrow window selection closes the drawer, not the conversation.
  await lead.waitFor();
  const threads = list(page, "Conversations");
  const search = page.getByRole("searchbox", {
    name: "Search threads",
    exact: true,
  });
  const magnifier = button(page, "Search conversations");
  const add = button(page, "New thread");
  await threads.waitFor();
  await threads.getByText("Release", { exact: true }).waitFor();
  assert.equal(await threads.getByRole("listitem").count(), 3);
  assert.equal(
    await page.getByText("Recent conversations", { exact: true }).count(),
    0,
  );
  assert.equal(await search.count(), 0);
  assert.equal(await lead.getAttribute("aria-current"), "true");
  assert(
    await lead
      .locator("..")
      .getByRole("button", { name: "Search conversations", exact: true })
      .count(),
  );
  await lead.focus();
  await page.keyboard.press("Tab");
  assert(
    await magnifier.evaluate(
      (el) => el === document.activeElement && el.matches(":focus-visible"),
    ),
  );
  assert(
    await lead.evaluate(
      (el) => getComputedStyle(el.parentElement).boxShadow === "none",
    ),
  );
  await page.keyboard.press("Shift+Tab");
  assert(
    await lead.evaluate(
      (el) =>
        el === document.activeElement &&
        getComputedStyle(el).boxShadow === "none" &&
        getComputedStyle(el.parentElement).boxShadow !== "none",
    ),
    "the focus ring belongs to the whole bot row, not only the label",
  );
  const first = await magnifier.boundingBox();
  const second = await add.boundingBox();
  assert(first && second && first.x < second.x && first.y === second.y);
  const more = button(page, "3 more");
  assert.equal(await more.innerText(), "3 more");
  await capture("01-sidebar");
  await more.click();
  await threads.getByText("Roadmap", { exact: true }).waitFor();
  assert.equal(await threads.getByRole("listitem").count(), 6);
  assert.equal(
    await search.count(),
    0,
    "expanding the list does not open search",
  );
  await capture("02-more");
  await button(page, "Show less").click();
  assert.equal(await threads.getByRole("listitem").count(), 3);

  await magnifier.press("Enter");
  await search.waitFor();
  assert(await search.evaluate((input) => document.activeElement === input));
  assert((await search.boundingBox()).height <= 28);
  await search.fill("road");
  await threads.getByText("Roadmap", { exact: true }).waitFor();
  assert.equal(await threads.getByRole("listitem").count(), 1);
  await capture("03-search");
  await search.fill("nothing matches");
  await page.getByText("No thread matches.", { exact: true }).waitFor();
  await search.press("Escape");
  await search.waitFor({ state: "hidden" });
  assert(
    await magnifier.evaluate((trigger) => document.activeElement === trigger),
  );
  assert.equal(await threads.getByRole("listitem").count(), 3);

  await add.click();
  await drawer.waitFor({ state: "hidden" });
  await openBots();
  await threads.getByText("New thread", { exact: true }).waitFor();
  await button(page, "Collapse Channels").click();
  await button(page, "Collapse Bots").click();
  await threads.waitFor({ state: "hidden" });
  assert.equal(await add.count(), 0);
  await capture("04-collapsed");
  await button(page, "Projects").click();
  // In an overlay, finish closing the left drawer before switching views.
  if (await drawer.isVisible()) {
    await page.keyboard.press("Escape");
    await drawer.waitFor({ state: "hidden" });
  }
  await openBots();
  assert(await button(page, "Expand Bots").isVisible());
  assert(await button(page, "Expand Channels").isVisible());
  await button(page, "Expand Bots").click();
  await threads.getByText("New thread", { exact: true }).waitFor();

  if (await drawer.isVisible()) {
    await page.keyboard.press("Escape");
    await drawer.waitFor({ state: "hidden" });
  }
  const composer = page.getByRole("textbox", {
    name: "Message Lead",
    exact: true,
  });
  await composer.fill("demora");
  await composer.press("Enter");
  const stop = button(page, "Stop");
  await stop.waitFor();
  await openBots();
  const dots = lead.locator("[data-bot-avatar-working]");
  await dots.waitFor();
  assert.equal(await dots.locator(":scope > span").count(), 3);
  const animation = () =>
    dots.locator(":scope > span").evaluateAll((items) =>
      items.map((dot) => ({
        name: getComputedStyle(dot).animationName,
        delay: getComputedStyle(dot).animationDelay,
      })),
    );
  assert.deepEqual(
    (await animation()).map((item) => item.delay),
    ["0s", "0.14s", "0.28s"],
  );
  assert((await animation()).every((item) => item.name === "bot-working-dot"));
  assert((await lead.getAttribute("aria-describedby")).split(" ").length >= 2);
  await capture("05-working");
  await page.emulateMedia({ reducedMotion: "reduce" });
  assert((await animation()).every((item) => item.name === "none"));
  await page.emulateMedia({ reducedMotion: "no-preference" });
  if (await drawer.isVisible()) {
    await page.keyboard.press("Escape");
    await drawer.waitFor({ state: "hidden" });
  }
  await stop.click();
  await openBots();
  await dots.waitFor({ state: "hidden" });
}
