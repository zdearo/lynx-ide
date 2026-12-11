import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHmac, randomBytes } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const relayScript = new URL(
  "../../services/bot-relay/relay.py",
  import.meta.url,
);
const connections = "[data-bot-connections]";

/**
 * Exercise the native Bot Connections UI against a real loopback relay. The caller supplies its
 * disposable Tauri session with the fixture bot selected and its inspector open to Connections.
 * Never capture the test signing secret, administrative key, or any real access information.
 */
export async function verifyBotConnections(session, botId, capture = null) {
  const profile = await mkdtemp(join(tmpdir(), "lynx-relay-e2e-"));
  const admin = randomBytes(32).toString("hex");
  const relay = spawn(
    "python3",
    [
      decodeURIComponent(relayScript.pathname),
      "--port",
      "0",
      "--database",
      join(profile, "relay.sqlite"),
    ],
    {
      env: { ...process.env, LYNX_RELAY_ADMIN_TOKEN: admin },
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  const button = async (name) => {
    const element = await session.waitFor(
      () => session.find(`${connections} button`, name),
      6000,
      `Connections button ${name}`,
    );
    await session.click(element);
  };
  const seen = (selector, value) =>
    session.run(
      "return document.querySelector(arguments[0])?.textContent.includes(arguments[1]) ?? false",
      selector,
      value,
    );
  const tab = async (name) => {
    const element = await session.waitFor(
      () => session.find("[role=tab]", name),
      6000,
      `inspector tab ${name}`,
    );
    await session.click(element);
  };
  const local = () =>
    session.ipc("bots_connections", { botId, request: { action: "list" } });

  try {
    const port = await waitForRelay(relay);
    const origin = `http://127.0.0.1:${port}`;
    await button(/^Connect GitHub$/);
    await session.run(
      `for (const [name, value] of Object.entries(arguments[0])) {
        const field = document.querySelector('[data-bot-connections] input[name="' + name + '"]');
        if (!field) throw new Error('Missing connection input ' + name);
        field.value = value;
        field.dispatchEvent(new Event('input', { bubbles: true }));
      }`,
      { relay: origin, token: admin, repo: "lynx-fixture/checkout" },
    );
    await button(/^Create paused$/);
    const setup = "[data-bot-connection-setup]";
    await session.waitFor(
      () =>
        session.run("return !!document.querySelector('[name=webhook-secret]')"),
      7000,
      "new connection signing secret",
    );
    const secret = await session.run(
      "return document.querySelector('[name=webhook-secret]').value",
    );
    assert.equal(secret.length, 64);
    const uri = await session.run(
      "return document.querySelector('[name=webhook-url]').value",
    );
    assert.equal(new URL(uri).origin, origin);
    assert.equal((await local()).connections[0].enabled, false);
    await button(/^Hide secret$/);
    await session.waitFor(
      () =>
        session.run("return !document.querySelector('[name=webhook-secret]')"),
      6000,
      "secret removed before capturing",
    );
    await button(/^Send test$/);
    await session.waitFor(
      () => seen(setup, "Test received"),
      7000,
      "signed relay test",
    );
    await button(/^Enable$/);
    await session.waitFor(
      async () => (await local()).connections[0].enabled,
      7000,
      "relay enabled",
    );

    async function send(run, repo = "lynx-fixture/checkout", valid = true) {
      const raw = JSON.stringify({
        action: "completed",
        repository: { full_name: repo },
        workflow_run: { id: run, conclusion: "failure" },
        irrelevant: "External event text must not enter Activity",
      });
      const signature = createHmac("sha256", valid ? secret : "bad-key")
        .update(raw)
        .digest("hex");
      const result = await fetch(uri, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "X-GitHub-Event": "workflow_run",
          "X-Hub-Signature-256": `sha256=${signature}`,
        },
        body: raw,
        signal: AbortSignal.timeout(6000),
      });
      return [result.status, (await result.json()).status];
    }
    assert.equal((await send(1200, "different/repository"))[1], "ignored");
    assert.equal((await send(1200, "lynx-fixture/checkout", false))[0], 401);
    assert.deepEqual(await send(4192), [202, "received"]);
    assert.deepEqual(await send(4192), [200, "duplicate"]);
    // Do not click Refresh here. The desktop service must read the verified receipt itself.
    await session.waitFor(
      () => seen(setup, "Run #4192"),
      17000,
      "new receipt reaches Connections via the desktop poller",
    );
    assert.equal(await seen(setup, "External event text"), false);
    if (capture) await capture("lynx-bots-github-conexao");
    await tab(/^Activity$/);
    const activity = "[data-bot-connection-activity]";
    await session.waitFor(
      () => seen(activity, "Run #4192"),
      7000,
      "bot Activity reflects GitHub receipt",
    );
    assert.equal(await seen(activity, "Test received"), false);
    assert.equal(await seen(activity, "External event text"), false);
    if (capture) await capture("lynx-bots-github-atividade");

    await tab(/^Connections$/);
    // Content can be mounted lazily after switching tabs and the selected row is then closed.
    if (!(await session.find(`${connections} button`, /^Pause$/))) {
      await button(/^lynx-fixture\/checkout/);
    }
    await button(/^Pause$/);
    await session.waitFor(
      async () => !(await local()).connections[0].enabled,
      7000,
      "relay paused",
    );
    assert.deepEqual(await send(4193), [200, "paused"]);
    await button(/^Refresh$/);
    const final = await local();
    assert.equal(final.signingSecret, null);
    assert.equal(
      final.connections[0].recent.filter((item) => item.kind === "received")
        .length,
      1,
    );
    assert.equal(
      final.connections[0].recent.some((item) => item.runId === "4193"),
      false,
    );
    return {
      activeReceipt: 4192,
      ignoredWhilePaused: 4193,
      persistedDeliveries: 2,
    };
  } finally {
    relay.kill("SIGTERM");
    await rm(profile, { recursive: true, force: true });
  }
}

function waitForRelay(child) {
  return new Promise((resolve, reject) => {
    const timeout = setTimeout(() => {
      cleanup();
      reject(new Error("The test relay did not start."));
    }, 6000);
    let line = "";
    const cleanup = () => {
      clearTimeout(timeout);
      child.stdout.off("data", output);
      child.off("error", failed);
      child.off("close", failed);
    };
    function failed() {
      cleanup();
      reject(new Error("Unable to launch the Python relay fixture."));
    }
    function output(buffer) {
      line += buffer;
      const port = /listening on ([0-9]+)\n/.exec(line);
      if (!port) return;
      cleanup();
      resolve(Number(port[1]));
    }
    child.once("error", failed);
    child.once("close", failed);
    child.stdout.on("data", output);
  });
}
