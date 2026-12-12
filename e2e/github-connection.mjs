import assert from "node:assert/strict";

const demoCode = "lynx-demo-connection-code".padEnd(43, "0");
const button = (context, name) =>
  context.getByRole("button", { name, exact: true });
const githubDialog = (page) =>
  page.getByRole("dialog", { name: "GitHub", exact: true });
const settings = (page) => page.locator("[data-settings-page]");
const botPanel = (page) => page.locator("[data-bot-connections]");

async function dismissBotDrawer(page) {
  const drawer = page.locator(
    '[data-bot-inspector="overlay"][data-state="open"]',
  );
  if (await drawer.count()) {
    await button(drawer, "Close work panel").click();
    await drawer.waitFor({ state: "hidden" });
  }
}

async function openSettings(page) {
  await githubDialog(page).waitFor({ state: "hidden" });
  await dismissBotDrawer(page);
  await button(page, "Settings").click();
  await button(settings(page), "Connections").click();
}

async function openConnections(page, name) {
  const list = page.getByRole("list", { name: "Bots" });
  if (!(await list.isVisible())) {
    await dismissBotDrawer(page);
    if (!(await list.isVisible())) await button(page, "Bots").click();
  }
  await button(list, name).click();
  const tab = page.getByRole("tab", { name: "Connections", exact: true });
  if (!(await tab.isVisible()))
    await page.getByRole("button", { name: /^Follow work/ }).click();
  await tab.click();
}

async function openGitHub(page) {
  await button(botPanel(page), "Add connection").click();
  await page
    .getByRole("dialog", { name: "Add connection", exact: true })
    .getByRole("button", { name: /^GitHub/ })
    .click();
}

async function pick(page, repo, query, option) {
  await repo.press("Enter");
  const search = page.getByRole("combobox", {
    name: "Search repositories",
    exact: true,
  });
  await search.fill(query);
  await page.getByRole("option", { name: option, exact: true }).waitFor();
  await search.press("Enter");
  await repo.getByText(option, { exact: true }).waitFor();
}

async function grant(page, name, canComment) {
  const dialog = githubDialog(page);
  const repo = dialog.getByRole("combobox", {
    name: "Repository",
    exact: true,
  });
  await pick(page, repo, name, name);
  if (canComment)
    await dialog
      .getByRole("switch", { name: "Allow PR review comments", exact: true })
      .click();
  await button(dialog, "Grant to this bot").click();
  await dialog.getByText(name, { exact: true }).waitFor();
}

export async function runGitHubConnection(page, capture = () => {}) {
  await openSettings(page);
  await capture("01-settings-connections");
  await settings(page)
    .getByRole("button", { name: /^GitHub/ })
    .click();
  const dialog = githubDialog(page);
  const connect = button(dialog, "Connect with GitHub");
  await connect.waitFor();
  assert.equal(await dialog.locator("input").count(), 0);
  assert.match(
    await dialog.locator('[aria-current="step"]').innerText(),
    /Authorize/,
  );
  await capture("02-global-authorize");
  await connect.click();

  const code = dialog.getByRole("textbox", { name: "Connection code" });
  const verify = button(dialog, "Verify code");
  await code.waitFor();
  assert(await verify.isDisabled());
  await capture("03-global-code");
  await code.fill("x".repeat(43));
  await verify.click();
  await dialog.getByText(/code was not accepted/).waitFor();
  await capture("04-global-code-error");
  await code.fill(demoCode);
  await verify.click();
  await dialog.getByText("Not used by any bot", { exact: true }).waitFor();
  assert.equal(await button(dialog, "Grant to this bot").count(), 0);
  await capture("05-global-connected");
  await button(dialog, "Done").click();
  await button(settings(page), "Back to workspace").click();
  await settings(page).waitFor({ state: "hidden" });

  await openConnections(page, "Lead");
  await button(botPanel(page), "Add connection").click();
  const catalog = page.locator("[data-bot-connector-catalog]");
  await capture("catalog");
  await catalog.getByRole("searchbox").fill("github webhook");
  assert.equal(await catalog.getByRole("button").count(), 2);
  await catalog.getByText("Failed workflow alerts").click();
  const form = page.locator("[data-bot-connection-form]");
  assert.equal(await form.locator('[name="token"]').count(), 0);
  assert.equal(await form.locator('[name="relay"]').count(), 0);
  await form.locator('[name="repo"]').fill("demo/notice-only");
  await form
    .getByLabel(/Public HTTPS origin/)
    .fill("https://hooks.example.test");
  await capture("local");
  await button(form, "Back").click();
  await catalog.getByText("Pull requests and failed workflows").click();
  await button(form, "Manage GitHub access").click();
  await dialog.getByText("Connected in Lynx", { exact: true }).waitFor();
  const repo = dialog.getByRole("combobox", {
    name: "Repository",
    exact: true,
  });
  await repo.waitFor();
  assert(await button(dialog, "Grant to this bot").isDisabled());
  assert.equal(await connect.count(), 0);
  assert.equal(await button(dialog, "Remove account from Lynx").count(), 0);
  assert.equal(await dialog.locator("select").count(), 0);
  await capture("06-bot-no-access");

  await repo.press("Enter");
  const search = page.getByRole("combobox", {
    name: "Search repositories",
    exact: true,
  });
  await search.waitFor();
  assert(
    await search.evaluate((element) => element === document.activeElement),
  );
  await capture("07-bot-repository-picker");
  await search.fill("does not exist");
  await page.getByText("No matching repositories.", { exact: true }).waitFor();
  await search.press("Escape");
  await search.waitFor({ state: "hidden" });
  assert(await dialog.isVisible(), "Escape only closes the repository picker");
  await grant(page, "demo/checkout", false);
  await grant(page, "demo/platform-api", true);
  await dialog.getByText("Read only", { exact: true }).waitFor();
  await dialog.getByText("Read and comment", { exact: true }).waitFor();
  await capture("08-lead-access");

  await addGitHubWebhook(page, false);
  await button(botPanel(page), "Send test").click();
  await button(botPanel(page), "Enable").click();
  await botPanel(page).getByText("Active", { exact: true }).waitFor();

  await capture("active");
  await button(botPanel(page), "Configure triggers").click();
  const triggersDialog = page.getByRole("dialog", { name: "Triggers" });
  await triggersDialog.waitFor();
  await page.keyboard.press("Escape");
  await page
    .getByRole("dialog", { name: "Configuration" })
    .waitFor({ state: "visible" });
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  await openConnections(page, "Scout");
  await openGitHub(page);
  await dialog.getByText("Connected in Lynx", { exact: true }).waitFor();
  assert.equal(
    await dialog.getByText("demo/checkout", { exact: true }).count(),
    0,
  );
  assert.equal(await connect.count(), 0);
  await grant(page, "demo/platform-api", false);
  await capture("10-scout-access");
  await addGitHubWebhook(page, true, capture);
  await botPanel(page)
    .getByText(/This webhook is shared/)
    .waitFor();
  await capture("12-shared-webhook");

  await openConnections(page, "Lead");
  const leadRow = botPanel(page)
    .getByRole("button", { name: /^GitHub/ })
    .first();
  await leadRow.click();
  await button(dialog, "Remove access to demo/checkout").click();
  await dialog
    .getByText("demo/checkout", { exact: true })
    .waitFor({ state: "hidden" });
  assert(
    await dialog.getByText("demo/platform-api", { exact: true }).isVisible(),
  );
  await button(dialog, "Done").click();

  await openSettings(page);
  await settings(page)
    .getByRole("button", { name: /^GitHub/ })
    .click();
  await dialog.getByText("Used by 2 bots", { exact: true }).waitFor();
  await dialog.getByText("Lead, Scout", { exact: true }).waitFor();
  await capture("13-global-used-by");
  await button(dialog, "Remove account from Lynx").click();
  await capture("14-global-disconnect");
  await button(dialog, "Keep account").click();
  await button(dialog, "Remove account from Lynx").click();
  await button(dialog, "Remove account from Lynx").click();
  await dialog
    .getByText("Account removed from Lynx.", { exact: true })
    .waitFor();
  await button(dialog, "Done").click();
  await button(settings(page), "Back to workspace").click();
  await settings(page).waitFor({ state: "hidden" });
  await openConnections(page, "Scout");
  await botPanel(page).getByText("Access removed", { exact: true }).waitFor();
  await capture("15-trigger-source-paused");
}

async function addGitHubWebhook(page, reuse, capture = () => {}) {
  const dialog = githubDialog(page);
  await dialog.getByText("GitHub webhooks", { exact: true }).click();
  await button(dialog, "Set up GitHub event webhook").click();
  const hook = page.locator("[data-bot-connection-form]");
  const repo = hook.getByRole("combobox", {
    name: "GitHub repository",
    exact: true,
  });
  await pick(page, repo, "demo platform", "demo/platform-api");
  if (reuse) {
    await hook.getByText("Use an existing webhook", { exact: true }).waitFor();
    await capture("11-reuse-webhook");
    await hook.getByRole("button", { name: /^Use this webhook/ }).click();
  } else {
    await hook
      .getByLabel(/Public HTTPS origin/)
      .fill("https://hooks.example.test");
    await button(hook, "Create paused").click();
  }
  await page.locator('[role="dialog"]').waitFor({ state: "detached" });
}

export async function runGitHubUnavailable(page, capture = () => {}) {
  await openSettings(page);
  await settings(page)
    .getByRole("button", { name: /^GitHub/ })
    .click();
  const dialog = githubDialog(page);
  await dialog
    .getByText("GitHub sign-in unavailable", { exact: true })
    .waitFor();
  assert.equal(await button(dialog, "Connect with GitHub").count(), 0);
  assert.equal(await dialog.locator("input").count(), 0);
  await capture("16-unavailable");
}
