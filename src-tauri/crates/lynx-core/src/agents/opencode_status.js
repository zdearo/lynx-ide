// Installed by Lynx: OpenCode status plugin.
// Repair Lynx integration to regenerate this file.
import { spawn } from "node:child_process";

const relay = "__LYNX_RELAY_PATH__";
const working = new Set([
  "busy",
  "retry",
  "pending",
  "running",
  "working",
  "streaming",
  "active",
]);
const isID = (id) =>
  typeof id === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(id);

// A relay process is cheap, but one process per concurrent event can turn
// Working → Idle into Idle → Working. Queue the newest state behind any write
// already in flight. Do not accumulate an unbounded queue during an outage.
function statusReporter() {
  let desired;
  let delivered;
  let draining = false;

  function send(payload) {
    return new Promise((resolve) => {
      try {
        const child = spawn(relay, ["--agent-hook", "opencode"], {
          stdio: ["pipe", "ignore", "ignore"],
          windowsHide: true,
        });
        let inputFailed = false;
        child.once("error", () => resolve(false));
        child.once("close", (code) => resolve(code === 0 && !inputFailed));
        child.stdin.once("error", () => {
          inputFailed = true;
        });
        child.stdin.end(payload);
      } catch {
        resolve(false);
      }
    });
  }

  async function drain() {
    draining = true;
    while (desired !== delivered) {
      const next = desired;
      if (await send(next)) delivered = next;
      if (next === desired) break;
    }
    draining = false;
  }

  return (state, id) => {
    desired = JSON.stringify({
      type: "lynx.session.status",
      properties: { state, ...(isID(id) ? { sessionID: id } : {}) },
    });
    if (!draining && desired !== delivered) void drain();
  };
}

// OpenCode 1 sends both status:idle and the deprecated session.idle. Prefer
// the canonical signal after seeing it, so a duplicate cannot finish a new turn.
function legacyListener(client, report) {
  const parents = new Map();
  const active = new Map();
  const pending = new Map();
  const canonical = new Set();
  const failed = new Set();
  let owner;
  let queue = Promise.resolve();

  function rootOf(id) {
    const seen = new Set();
    while (isID(id) && parents.has(id) && !seen.has(id)) {
      seen.add(id);
      const parent = parents.get(id);
      if (parent === null) return id;
      id = parent;
    }
    return undefined;
  }

  async function remember(id, info) {
    if (parents.has(id)) return;
    if (!info && typeof client?.session?.get === "function") {
      let timer;
      try {
        const response = await Promise.race([
          client.session.get({ path: { id } }),
          new Promise((resolve) => {
            timer = setTimeout(resolve, 1500);
          }),
        ]);
        info = response?.data;
      } catch {
        return;
      } finally {
        clearTimeout(timer);
      }
    }
    if (info?.id !== id) return;
    const parent = info.parentID;
    if (parent == null || isID(parent)) parents.set(id, parent ?? null);
  }

  function publish() {
    for (const id of pending.values()) {
      if (rootOf(id) === owner) return report("needsYou", owner);
    }
    for (const [id, status] of active) {
      if (status === "working" && rootOf(id) === owner)
        return report("working", owner);
    }
    // A child finishing is not evidence that its parent is ready.
    if (active.get(owner) === "idle") {
      return report(failed.has(owner) ? "ready" : "finished", owner);
    }
    return report(active.get(owner) === "new" ? "ready" : "unknown", owner);
  }

  async function observe({ type, properties = {} }) {
    const id = properties.sessionID ?? properties.info?.id;
    if (!isID(id)) return;
    if (
      ![
        "session.created",
        "session.status",
        "session.idle",
        "session.deleted",
        "session.error",
        "permission.asked",
        "permission.replied",
      ].includes(type)
    )
      return;

    await remember(id, properties.info);
    const root = rootOf(id);
    if (!root) return;
    if (!owner) {
      if (
        root !== id ||
        (type !== "session.created" && type !== "session.status")
      )
        return;
      owner = id;
    }
    if (root !== owner) return;

    switch (type) {
      case "session.created":
        if (!active.has(id)) active.set(id, "new");
        break;
      case "session.status": {
        const status = properties.status?.type ?? properties.status;
        if (status === "idle") {
          canonical.add(id);
          active.set(id, "idle");
        } else if (working.has(status)) {
          // A retry of the same turn does not erase a pending approval.
          if (active.get(id) !== "working") failed.delete(id);
          active.set(id, "working");
        }
        break;
      }
      case "session.idle":
        if (!canonical.has(id)) active.set(id, "idle");
        break;
      case "permission.asked":
        if (isID(properties.id)) pending.set(properties.id, id);
        break;
      case "permission.replied":
        if (pending.get(properties.requestID) === id)
          pending.delete(properties.requestID);
        break;
      case "session.error":
        // Errors can precede a retry. In either case wait for actual idle.
        failed.add(id);
        break;
      case "session.deleted":
        for (const [request, session] of pending) {
          if (session === id) pending.delete(request);
        }
        active.delete(id);
        canonical.delete(id);
        failed.delete(id);
        parents.delete(id);
        if (owner === id) {
          owner = undefined;
          return report("unknown");
        }
        break;
    }
    publish();
  }

  return (event) => {
    queue = queue.then(() => observe(event)).catch(() => {});
    return queue;
  };
}

// OpenCode 2 can share one server among several terminals. Only a TUI plugin
// sees the selected conversation and inherits this terminal's Lynx session ID.
function watchTui(context, report) {
  const router = context?.ui?.router;
  const sessions = context?.data?.session;
  if (
    /^1\./.test(String(context?.app?.version ?? "")) ||
    typeof router?.current !== "function" ||
    typeof context?.data?.listen !== "function" ||
    typeof sessions?.status !== "function" ||
    typeof sessions?.root !== "function" ||
    typeof sessions?.family !== "function" ||
    typeof sessions?.get !== "function"
  )
    return;

  let owner;
  let sawActivity = false;
  let endedWithoutSuccess = false;
  function publish(details) {
    try {
      const route = router.current();
      const selected = route?.type === "session" ? route.sessionID : undefined;
      if (!isID(selected)) return report("unknown");
      const session = sessions.get(selected);
      if (!session) return report("unknown");
      const root =
        sessions.root(selected) ?? (session.parentID == null ? selected : null);
      // A prompt typed with a child selected would go to that child, not its worker.
      if (root !== selected) return report("unknown");
      if (owner !== root) {
        if (owner && sawActivity) {
          const previous = new Set([owner, ...(sessions.family(owner) ?? [])]);
          if ([...previous].some((id) => sessions.status(id) !== "idle"))
            return report("unknown");
        }
        owner = root;
        sawActivity = false;
        endedWithoutSuccess = false;
      }
      const eventSession = details?.data?.sessionID;
      if (eventSession === root) {
        if (details.type === "session.execution.started") {
          sawActivity = true;
          endedWithoutSuccess = false;
        } else if (
          details.type === "session.execution.failed" ||
          details.type === "session.execution.interrupted"
        ) {
          endedWithoutSuccess = true;
        }
      }

      const family = new Set([root, ...(sessions.family(root) ?? [])]);
      for (const id of family) {
        if (
          sessions.permission?.list(id)?.length ||
          sessions.form?.list(id, context.location)?.length
        ) {
          sawActivity = true;
          return report("needsYou", root);
        }
      }
      const levels = [...family].map((id) => sessions.status(id));
      if (levels.some((status) => working.has(status))) {
        sawActivity = true;
        return report("working", root);
      }
      // Reconnecting or missing data is not evidence that the worker ended.
      if (levels.some((status) => status !== "idle"))
        return report("unknown", root);
      return report(
        sawActivity && !endedWithoutSuccess ? "finished" : "ready",
        root,
      );
    } catch {
      report("unknown");
    }
  }

  const stop = context.data.listen(({ details } = {}) => publish(details));
  // A route can change, or reconnect can refresh cached status without an event.
  const tick = setInterval(() => publish(), 250);
  tick.unref?.();
  publish();
  return () => {
    clearInterval(tick);
    stop();
  };
}

export default {
  id: "lynx.agent-status",
  async server({ client } = {}) {
    if (!process.env.LYNX_SESSION_ID) return {};
    const onEvent = legacyListener(client, statusReporter());
    return { event: ({ event }) => onEvent(event) };
  },
  setup(context) {
    if (process.env.LYNX_SESSION_ID) return watchTui(context, statusReporter());
  },
};
