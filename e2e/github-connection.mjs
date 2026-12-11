import assert from "node:assert/strict";

const demoCode = "lynx-demo-connection-code".padEnd(43, "0");
const button = (context, name) =>
  context.getByRole("button", { name, exact: true });
const githubDialog = (page) =>
  page.getByRole("dialog", { name: "GitHub", exact: true });

async function openCatalog(page) {
  await button(page, "Add connection").click();
  return page.getByRole("dialog", { name: "Connect an app", exact: true });
}

async function openConnections(page) {
  await button(page, "Bots").click();
  await button(page.getByRole("list", { name: "Bots" }), "Lead").click();
  await page.getByRole("button", { name: /^Follow work/ }).click();
  await page.getByRole("tab", { name: "Connections", exact: true }).click();
}

export async function runGitHubConnection(page, capture = () => {}) {
  await openConnections(page);
  const catalog = await openCatalog(page);
  await catalog.waitFor();
  await capture("01-catalog");
  await catalog.getByRole("button", { name: /^GitHub/ }).click();
  const dialog = githubDialog(page);
  const connect = button(dialog, "Connect with GitHub");
  await connect.waitFor();
  assert.equal(await dialog.locator("input").count(), 0);
  assert.match(
    await dialog.locator('[aria-current="step"]').innerText(),
    /Authorize/,
  );
  await capture("02-connect");
  const webhooks = dialog.getByText("GitHub webhooks", { exact: true });
  await webhooks.click();
  assert(await button(dialog, "Set up GitHub event webhook").isVisible());
  assert(await button(dialog, "Set up GitHub CI webhook").isVisible());
  await capture("03-webhooks");
  await webhooks.click();
  await connect.click();

  const code = dialog.getByRole("textbox", { name: "Connection code" });
  const verify = button(dialog, "Verify code");
  await code.waitFor();
  assert(await verify.isDisabled());
  assert.equal(
    await dialog.getByText("GitHub webhooks", { exact: true }).count(),
    0,
  );
  await capture("04-paste-code");
  await code.fill("x".repeat(43));
  await verify.click();
  await dialog.getByText(/code was not accepted/).waitFor();
  await capture("05-code-error");
  await code.fill(demoCode);
  await verify.click();

  const repo = dialog.getByRole("combobox", {
    name: "Repository",
    exact: true,
  });
  const grant = button(dialog, "Grant to this bot");
  await repo.waitFor();
  assert(await grant.isDisabled());
  assert.equal(await dialog.locator("select").count(), 0);
  await capture("06-choose-repository");
  await repo.press("Enter");
  const search = page.getByRole("combobox", {
    name: "Search repositories",
    exact: true,
  });
  await search.waitFor();
  assert(
    await search.evaluate((element) => element === document.activeElement),
  );
  await capture("07-repositories-open");
  await search.fill("does not exist");
  await page.getByText("No matching repositories.", { exact: true }).waitFor();
  await search.press("Escape");
  await search.waitFor({ state: "hidden" });
  assert(await dialog.isVisible(), "Escape only closes the repository picker");
  await repo.press("Enter");
  await search.fill("demo platform");
  await page
    .getByRole("option", { name: "demo/platform-api", exact: true })
    .waitFor();
  assert.equal(await page.getByRole("option").count(), 1);
  await search.press("Enter");
  await repo.getByText("demo/platform-api", { exact: true }).waitFor();
  assert.equal(await repo.innerText(), "demo/platform-api");
  await grant.click();
  await dialog.getByText("Available to this bot", { exact: true }).waitFor();
  assert(
    await dialog.getByText("demo/platform-api", { exact: true }).isVisible(),
  );
  await capture("08-connected");

  await button(dialog, "Revoke from this bot").click();
  await dialog.getByText("No access for this bot", { exact: true }).waitFor();
  assert(await dialog.getByText("demo-owner", { exact: true }).isVisible());
  await button(dialog, "Remove account from Lynx").click();
  await capture("09-disconnect-confirmation");
  await button(dialog, "Keep account").click();
  await button(dialog, "Remove account from Lynx").click();
  await button(dialog, "Remove account from Lynx").click();
  await dialog
    .getByText("Account removed from Lynx.", { exact: true })
    .waitFor();
  await connect.waitFor();
}

export async function runGitHubUnavailable(page, capture = () => {}) {
  await openConnections(page);
  const catalog = await openCatalog(page);
  await catalog.getByRole("button", { name: /^GitHub/ }).click();
  const dialog = githubDialog(page);
  await dialog
    .getByText("GitHub sign-in unavailable", { exact: true })
    .waitFor();
  assert.equal(await button(dialog, "Connect with GitHub").count(), 0);
  assert.equal(await dialog.locator("input").count(), 0);
  assert(
    await dialog.getByText("GitHub webhooks", { exact: true }).isVisible(),
  );
  await capture("10-unavailable");
}
