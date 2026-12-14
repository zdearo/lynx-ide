import { describe, expect, it } from "vitest";

import { copy } from "@/ui-copy";
import { windowMenuModel } from "@/windows/window-menu-model";
import type { WindowInfo } from "@/windows/window-types";

const windows: WindowInfo[] = [
  { label: "main", number: 1, claims: [] },
  {
    label: "work-1",
    number: 2,
    claims: [{ kind: "project", id: "p1" }],
  },
  {
    label: "work-2",
    number: 3,
    claims: [{ kind: "bot", id: "b1" }],
  },
];

describe("window menu model", () => {
  it("offers a new window and the other windows when main owns the claim", () => {
    const model = windowMenuModel(
      { kind: "worktree", id: "/repo" },
      "main",
      windows,
    );

    expect(model.owner).toBe("main");
    expect(model.ownerIsMain).toBe(true);
    expect(model.ownerNumber).toBeNull();
    expect(model.showOwner).toBe(false);
    expect(model.returnToMain).toBe(false);
    expect(model.moveTargets).toEqual([
      { label: "work-1", number: 2, current: false },
      { label: "work-2", number: 3, current: false },
    ]);
  });

  it("shows the owner and allows returning to main from the main window", () => {
    const model = windowMenuModel(
      { kind: "project", id: "p1" },
      "main",
      windows,
    );

    expect(model.owner).toBe("work-1");
    expect(model.ownerNumber).toBe(2);
    expect(model.ownerIsMain).toBe(false);
    expect(model.showOwner).toBe(true);
    expect(model.returnToMain).toBe(true);
    expect(model.moveTargets).toEqual([
      { label: "main", number: null, current: true },
      { label: "work-2", number: 3, current: false },
    ]);
  });

  it("hides Show in the owning secondary window but keeps Return to main", () => {
    const model = windowMenuModel(
      { kind: "project", id: "p1" },
      "work-1",
      windows,
    );

    expect(model.showOwner).toBe(false);
    expect(model.returnToMain).toBe(true);
    expect(model.moveTargets).toEqual([
      { label: "main", number: null, current: false },
      { label: "work-2", number: 3, current: false },
    ]);
  });

  it("uses the contextual owner for claims that follow a worktree", () => {
    const model = windowMenuModel(
      { kind: "terminal", id: "session-1" },
      "main",
      windows,
      "work-1",
    );

    expect(model.owner).toBe("work-1");
    expect(model.showOwner).toBe(true);
    expect(model.returnToMain).toBe(true);
  });

  it("keeps Open in new window available with no other window to move to", () => {
    const model = windowMenuModel({ kind: "bot", id: "b1" }, "main", [
      { label: "main", number: 1, claims: [] },
    ]);

    expect(model.owner).toBe("main");
    expect(model.moveTargets).toEqual([]);
    expect(model.returnToMain).toBe(false);
  });
});

describe("window copy", () => {
  it("is registered on the shared copy and keeps the English labels", () => {
    expect(copy.windows.menu).toBe("Window");
    expect(copy.windows.openInNewWindow).toBe("Open in new window");
    expect(copy.windows.moveToWindow).toBe("Move to window");
    expect(copy.windows.mainWindow).toBe("Main window");
    expect(copy.windows.windowNumber(2)).toBe("Window 2");
    expect(copy.windows.showMainWindow).toBe("Show main window");
    expect(copy.windows.showWindow(3)).toBe("Show window 3");
    expect(copy.windows.returnToMain).toBe("Return to main window");
  });
});
