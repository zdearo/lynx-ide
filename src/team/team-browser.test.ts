import { afterEach, expect, test, vi } from "vitest";
import type { BrowserInstanceInfo, PageOwner } from "@/bindings";
import {
  browserNodeSize,
  createWorkspaceBrowser,
  placeBrowserNodes,
  readBrowserNodeLayouts,
  resolveBrowserCorner,
  saveBrowserNodeLayout,
  workspaceBrowserInstances,
  workspaceBrowserTabs,
  resolveBrowserTabId,
} from "./team-browser";

const api = vi.hoisted(() => ({
  createInstance: vi.fn(),
  openInstance: vi.fn(),
  reveal: vi.fn(),
}));
vi.mock("@/browser/registry/browser-registry-store", () => ({
  useBrowserRegistry: { getState: () => api },
}));
vi.mock("@/browser/hub/browser-reveal", () => ({
  useBrowserReveal: { getState: () => api },
}));
afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

const workspace: PageOwner = { kind: "workspace", worktreePath: "/first" };
function browser(
  id: string,
  owner: PageOwner = workspace,
): BrowserInstanceInfo {
  return {
    id,
    owner,
    title: id,
    profileId: "default",
    tabs: [],
    selectedTabId: null,
    agentTabId: null,
    createdAt: 1,
    updatedAt: 1,
  };
}
test("workspace includes its agent browsers exactly once and excludes private, bot and other worktree browsers", () => {
  const a = { ...browser("one"), agentTabId: "tab" };
  expect(
    workspaceBrowserInstances(
      [
        browser("personal", { kind: "personal" }),
        a,
        browser("bot", { kind: "bot", id: "x" }),
        browser("other", { kind: "workspace", worktreePath: "/second" }),
        a,
      ],
      "/first",
    ),
  ).toEqual([a]);
});
test("one node per tab survives selection changes and reveals a specific sibling", () => {
  const instance = browser("one");
  instance.tabs = ["dashboard", "docs", "saved"].map((id, position) => ({
    id,
    instanceId: instance.id,
    position,
    title: id,
    url: "https://example.org/" + id,
    page: position === 2 ? null : position + 1,
    selected: position === 0,
    agentPage: position === 1,
    createdAt: 1,
    updatedAt: 1,
  }));
  instance.selectedTabId = "dashboard";
  const nodes = () =>
    workspaceBrowserTabs([instance, instance, browser("empty")], "/first");
  const ids = ["dashboard", "docs", "saved"];
  expect(nodes().map((node) => node.id)).toEqual(ids);
  expect(resolveBrowserTabId(instance, "docs")).toBe("docs");
  instance.selectedTabId = "saved";
  expect(resolveBrowserTabId(instance)).toBe("saved");
  expect(nodes().map((node) => node.id)).toEqual(ids);
  expect([...placeBrowserNodes(nodes(), {}, []).keys()]).toEqual(ids);
});
test("empty canvas creation requests just one reveal and leaves opening to the receiving canvas", async () => {
  const a = browser("one");
  api.createInstance.mockResolvedValue(a);
  api.openInstance.mockResolvedValue(undefined);
  expect(await createWorkspaceBrowser("/first")).toBe(a);
  expect(api.createInstance).toHaveBeenCalledWith(workspace);
  expect(api.reveal).toHaveBeenCalledWith("/first", "one");
  expect(api.openInstance).not.toHaveBeenCalled();
});
test("layout persists per worktree, with the expanded size intact under a minimized header", () => {
  const storage = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => storage.get(k),
    setItem: (k: string, v: string) => storage.set(k, v),
  });
  const layout = { x: -50, y: 80, width: 610, height: 410, minimized: true };
  saveBrowserNodeLayout("/first", "a", layout);
  expect(readBrowserNodeLayouts("/second")).toEqual({});
  expect(readBrowserNodeLayouts("/first").a).toEqual(layout);
  expect(browserNodeSize(layout)).toEqual({ width: 610, height: 32 });
});
test("a dragged node clears terminals and the next browser clears it", () => {
  const p = placeBrowserNodes(
    [browser("a"), browser("b")],
    {},
    [{ id: "term", corner: { x: 0, y: 0 }, size: { width: 580, height: 400 } }],
    { instanceId: "a", position: { x: 0, y: 0 } },
  );
  expect(p.get("a")?.corner).toEqual({ x: 0, y: 424 });
  const b = p.get("b")!.corner;
  expect(b.x >= 584 || b.y >= 848).toBe(true);
});
test("long columns never stop the collision search inside a terminal", () => {
  const obstacles = Array.from({ length: 70 }, (_, i) => ({
    id: String(i),
    corner: { x: 0, y: i * 324 },
    size: { width: 600, height: 300 },
  }));
  const corner = resolveBrowserCorner(
    { x: 0, y: 0 },
    { width: 340, height: 240 },
    obstacles,
  );
  expect(corner.x >= 624 || corner.y >= 70 * 324).toBe(true);
});
