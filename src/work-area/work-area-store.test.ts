import { beforeEach, describe, expect, it } from "vitest";

import { shownTab, useWorkAreaStore } from "./work-area-store";

const state = () => useWorkAreaStore.getState();

describe("work area", () => {
  beforeEach(() =>
    useWorkAreaStore.setState({ open: false, sections: [], active: {} }),
  );

  it("shows the picked tab, or the newest when it is gone", () => {
    expect(shownTab(["file:a", "file:b"], "file:a")).toBe("file:a");
    expect(shownTab(["file:a", "file:b"], "file:c")).toBe("file:b");
    expect(shownTab([], "file:c")).toBeNull();
    // A view has no tab and is shown anyway.
    expect(shownTab(["file:a"], "section:changes")).toBe("section:changes");
  });

  it("opens on what is revealed, and keeps Changes while it picks files", () => {
    state().reveal("/w", "terminal:1");
    expect(state().open).toBe(true);
    expect(state().active["/w"]).toBe("terminal:1");

    state().reveal("/w", "section:changes");
    state().reveal("/w", "file:a");
    expect(state().active["/w"]).toBe("section:changes");
  });
});
