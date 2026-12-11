import { readFileSync } from "node:fs";
import { EventEmitter } from "node:events";
import { runInNewContext } from "node:vm";
import { describe, expect, it } from "vitest";

// Exercise the actual installed JS template in a local VM, with a simulated
// OpenCode API and a controlled relay process instead of an authenticated CLI.
const source = readFileSync(
  new URL(
    "../../src-tauri/crates/lynx-core/src/agents/opencode_status.js",
    import.meta.url,
  ),
  "utf8",
)
  .replace('import { spawn } from "node:child_process";', "")
  .replace(
    'const relay = "__LYNX_RELAY_PATH__";',
    'const relay = "fixture-lynx";',
  )
  .replace("export default", "globalThis.plugin =");

const tick = () => new Promise((resolve) => setImmediate(resolve));

function terminal(sessionID, hold = false) {
  const packets = [];
  const pending = [];
  const intervals = new Set();
  const scope = {
    process: { env: sessionID ? { LYNX_SESSION_ID: sessionID } : {} },
    setTimeout,
    clearTimeout,
    setInterval(fn) {
      intervals.add(fn);
      return fn;
    },
    clearInterval(fn) {
      intervals.delete(fn);
    },
    spawn(file, args) {
      expect(file).toBe("fixture-lynx");
      expect(args).toEqual(["--agent-hook", "opencode"]);
      const child = new EventEmitter();
      child.stdin = new EventEmitter();
      child.stdin.end = (body) => {
        packets.push(JSON.parse(body));
        const close = () => child.emit("close", 0);
        if (hold) pending.push(close);
        else queueMicrotask(close);
      };
      return child;
    },
  };
  runInNewContext(source, scope);
  return {
    plugin: scope.plugin,
    packets,
    pending,
    intervals,
    states: () => packets.map((packet) => packet.properties.state),
  };
}

const created = (id, parentID = undefined) => ({
  type: "session.created",
  properties: { info: { id, parentID, title: "Private prompt or title" } },
});
const v1 = (type, sessionID, rest = {}) => ({
  type,
  properties: { sessionID, ...rest },
});
const legacyState = (id, type) =>
  v1("session.status", id, { status: { type } });

async function post(terminal, events, client) {
  const { event } = await terminal.plugin.server({ client });
  for (const payload of events) {
    await event({ event: payload });
    await tick();
  }
  return event;
}

function sharedServer() {
  const data = new Map([
    ["ses_a", { status: "idle" }],
    ["ses_b", { status: "idle" }],
    ["ses_child_a", { status: "idle", parentID: "ses_a" }],
  ]);
  const listeners = new Set();
  return {
    data,
    listeners,
    signal(type, sessionID) {
      for (const listener of listeners)
        listener({ details: { type, data: { sessionID } } });
    },
    pane(id) {
      let selected = id;
      return {
        select(value) {
          selected = value;
        },
        context: {
          app: { version: "2.0.18" },
          ui: {
            router: {
              current: () => ({ type: "session", sessionID: selected }),
            },
          },
          data: {
            listen(fn) {
              listeners.add(fn);
              return () => listeners.delete(fn);
            },
            session: {
              get: (id) => data.get(id),
              root: (id) => data.get(id)?.parentID ?? id,
              family: (id) =>
                [...data]
                  .filter(([, session]) => session.parentID === id)
                  .map(([key]) => key),
              status: (id) => data.get(id)?.status,
              permission: { list: (id) => data.get(id)?.permissions },
              form: { list: (id) => data.get(id)?.forms },
            },
          },
        },
      };
    },
  };
}

describe("OpenCode 1 status relay", () => {
  it("unblocks the same worker on canonical idle, not a duplicate from the previous turn", async () => {
    const worker = terminal("pty_a");
    await post(worker, [
      created("ses_a"),
      legacyState("ses_a", "busy"),
      legacyState("ses_a", "idle"),
      v1("session.idle", "ses_a"),
      legacyState("ses_a", "busy"),
      v1("session.idle", "ses_a"),
    ]);
    expect(worker.states()).toEqual([
      "ready",
      "working",
      "finished",
      "working",
    ]);
    expect(
      worker.packets.every(
        ({ properties }) => properties.sessionID === "ses_a",
      ),
    ).toBe(true);
    expect(JSON.stringify(worker.packets)).not.toContain("Private prompt");
  });

  it("handles legacy idle and resumed sessions without a creation event", async () => {
    const worker = terminal("pty_a");
    await post(
      worker,
      [legacyState("ses_resumed", "busy"), v1("session.idle", "ses_resumed")],
      {
        session: { get: async ({ path: { id } }) => ({ data: { id } }) },
      },
    );
    expect(worker.states()).toEqual(["working", "finished"]);
  });

  it("holds the parent worker for a running child or a pending approval", async () => {
    const worker = terminal("pty_a");
    const notify = await post(worker, [
      created("ses_a"),
      legacyState("ses_a", "busy"),
      created("ses_child_a", "ses_a"),
      legacyState("ses_child_a", "busy"),
      created("ses_other"),
      legacyState("ses_other", "idle"),
      legacyState("ses_a", "idle"),
      v1("permission.asked", "ses_child_a", { id: "per_demo" }),
      legacyState("ses_child_a", "idle"),
    ]);
    expect(worker.states()).toEqual(["ready", "working", "needsYou"]);
    await notify({
      event: v1("permission.replied", "ses_other", { requestID: "per_demo" }),
    });
    expect(worker.states().at(-1)).toBe("needsYou");
    await notify({
      event: v1("permission.replied", "ses_child_a", { requestID: "per_demo" }),
    });
    expect(worker.states().at(-1)).toBe("finished");
  });

  it("does not start an idle relay while a busy relay can still finish out of order", async () => {
    const worker = terminal("pty_a", true);
    const notify = await post(worker, [created("ses_a")]);
    worker.pending.shift()();
    await tick();
    await notify({ event: legacyState("ses_a", "busy") });
    await notify({ event: legacyState("ses_a", "idle") });
    expect(worker.states()).toEqual(["ready", "working"]);
    worker.pending.shift()();
    await tick();
    expect(worker.states()).toEqual(["ready", "working", "finished"]);
    worker.pending.shift()();
  });

  it("does not assume an unknown or external session is ready", async () => {
    const unknown = terminal("pty_a");
    await post(unknown, [legacyState("ses_unknown", "idle")]);
    expect(unknown.packets).toEqual([]);
    const external = terminal();
    expect(await external.plugin.server({})).toEqual({});
  });
});

describe("OpenCode 2 per-terminal TUI status", () => {
  it("keeps two panes isolated while the parent and child finish separately", async () => {
    const server = sharedServer();
    const a = terminal("pty_a");
    const b = terminal("pty_b");
    const stopA = a.plugin.setup(server.pane("ses_a").context);
    const stopB = b.plugin.setup(server.pane("ses_b").context);
    await tick();
    server.data.get("ses_a").status = "running";
    server.signal("session.execution.started", "ses_a");
    await tick();
    server.data.get("ses_child_a").status = "running";
    server.data.get("ses_a").status = "idle";
    server.signal("session.execution.succeeded", "ses_a");
    await tick();
    expect(a.states()).toEqual(["ready", "working"]);
    expect(b.states()).toEqual(["ready"]);
    server.data.get("ses_b").status = "running";
    server.signal("session.execution.started", "ses_b");
    server.data.get("ses_child_a").status = "idle";
    server.signal("session.execution.succeeded", "ses_child_a");
    await tick();
    expect(a.states()).toEqual(["ready", "working", "finished"]);
    expect(b.states()).toEqual(["ready", "working"]);
    expect(
      a.packets.every(({ properties }) => properties.sessionID === "ses_a"),
    ).toBe(true);
    expect(
      b.packets.every(({ properties }) => properties.sessionID === "ses_b"),
    ).toBe(true);
    stopA();
    stopB();
    expect(server.listeners.size).toBe(0);
    expect(a.intervals.size + b.intervals.size).toBe(0);
  });

  it("retains approval and does not turn an interrupted turn into success", async () => {
    const server = sharedServer();
    const worker = terminal("pty");
    const stop = worker.plugin.setup(server.pane("ses_a").context);
    await tick();
    server.data.get("ses_a").status = "running";
    server.signal("session.execution.started", "ses_a");
    await tick();
    server.data.get("ses_child_a").forms = [{ id: "ask" }];
    server.signal("form.created", "ses_child_a");
    await tick();
    server.data.get("ses_a").status = "idle";
    server.signal("session.execution.interrupted", "ses_a");
    await tick();
    expect(worker.states()).toEqual(["ready", "working", "needsYou"]);
    server.data.get("ses_child_a").forms = [];
    server.signal("form.replied", "ses_child_a");
    await tick();
    expect(worker.states()).toEqual(["ready", "working", "needsYou", "ready"]);
    stop();
  });

  it("treats missing status, a selected child and a pane switch mid-turn as unconfirmed", async () => {
    const server = sharedServer();
    const pane = server.pane("ses_a");
    const worker = terminal("pty");
    const stop = worker.plugin.setup(pane.context);
    await tick();
    server.data.get("ses_a").status = undefined;
    server.signal("server.connected", "ses_a");
    await tick();
    expect(worker.states().at(-1)).toBe("unknown");
    server.data.get("ses_a").status = "running";
    server.signal("session.execution.started", "ses_a");
    await tick();
    pane.select("ses_child_a");
    for (const refresh of worker.intervals) refresh();
    await tick();
    expect(worker.states().at(-1)).toBe("unknown");
    pane.select("ses_b");
    for (const refresh of worker.intervals) refresh();
    await tick();
    expect(worker.states().at(-1)).toBe("unknown");
    stop();
  });

  it("does not accidentally run as a second producer in a V1 or shared server context", () => {
    const server = sharedServer();
    const worker = terminal("pty");
    worker.plugin.setup({ data: server.pane("ses_a").context.data });
    const pane = server.pane("ses_a");
    pane.context.app.version = "1.19.5";
    worker.plugin.setup(pane.context);
    expect(server.listeners.size).toBe(0);
    expect(worker.packets).toEqual([]);
  });
});
