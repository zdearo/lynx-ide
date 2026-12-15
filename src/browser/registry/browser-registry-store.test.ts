import { beforeEach, expect, test, vi } from "vitest";
import type { BrowserInstanceInfo, BrowserTabState } from "@/bindings";
import { useBrowserRegistry } from "./browser-registry-store";

const open = vi.hoisted(() => vi.fn());
vi.mock("@/bindings", () => ({
  commands: { browserTabOpen: open },
  events: {},
}));

function instance(id: string): BrowserInstanceInfo {
  return {
    id,
    owner: { kind: "personal" },
    title: id,
    profileId: "default",
    selectedTabId: "tab",
    agentTabId: null,
    createdAt: 1,
    updatedAt: 1,
    tabs: [
      {
        id: "tab",
        instanceId: id,
        position: 0,
        title: "New tab",
        url: "",
        page: null,
        selected: true,
        agentPage: false,
        createdAt: 1,
        updatedAt: 1,
      },
    ],
  };
}
function state(instanceId: string): BrowserTabState {
  return {
    tabId: "tab",
    instanceId,
    owner: { kind: "personal" },
    page: 5,
    url: "https://example.org/",
    title: "Example",
    loading: false,
    canGoBack: false,
    canGoForward: false,
    error: null,
    detached: false,
    agent: null,
    holder: null,
    agentReadsPage: false,
    viewport: null,
    ownerSessionId: null,
    sharedMemberIds: [],
    agentPage: false,
    open: true,
    zoomPercent: 100,
    muted: false,
  };
}
const store = useBrowserRegistry.getState;
beforeEach(() => {
  open.mockReset();
  store().applySnapshot({ instances: [instance("source")], tabs: [] });
});
function delayedOpen() {
  let finish!: () => void;
  open.mockReturnValueOnce(
    new Promise((resolve) => {
      finish = () => resolve({ status: "ok", data: state("source") });
    }),
  );
  const pending = store().openInstance("source");
  return async () => {
    finish();
    await pending;
  };
}
test("opening a browser targets the tab without changing the global shown page", async () => {
  await delayedOpen()();
  expect(open).toHaveBeenCalledWith("tab", false);
  expect(store().states.tab).toEqual(state("source"));
});
test("closing during open cannot resurrect the deleted tab", async () => {
  const finish = delayedOpen();
  store().applyInstances([]);
  await finish();
  expect(store().states.tab).toBeUndefined();
});
test("a late open response cannot overwrite the destination of a moved tab", async () => {
  const finish = delayedOpen();
  store().applyInstances([instance("destination")]);
  store().applyTabState(state("destination"));
  await finish();
  expect(store().states.tab?.instanceId).toBe("destination");
});
test("newer navigation events take precedence over a delayed open response", async () => {
  const finish = delayedOpen();
  store().applyTabState({
    ...state("source"),
    url: "https://example.org/newer",
  });
  await finish();
  expect(store().states.tab?.url).toBe("https://example.org/newer");
});

test("agent activity expires per page and a release cancels all pending timers", () => {
  vi.useFakeTimers();
  try {
    store().noteAgentActivity(2, "Claude Code", "First action");
    store().noteAgentActivity(3, "OpenCode", "Other page");
    vi.advanceTimersByTime(30_000);
    store().noteAgentActivity(2, "Claude Code", "Latest action");
    vi.advanceTimersByTime(10_000);
    expect(store().agentActions[2]?.summary).toBe("Latest action");
    expect(store().agentActions[3]).toBeUndefined();
    store().releaseAgentActivity();
    expect(store().agentActions).toEqual({});
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    store().releaseAgentActivity();
    vi.useRealTimers();
  }
});
