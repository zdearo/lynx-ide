import { describe, expect, it } from "vitest";

import { botPlacement } from "@/bots/bot-window-scope";
import type { WindowInfo } from "@/windows/window-types";

const windows: WindowInfo[] = [
  { label: "main", number: 1, claims: [] },
  {
    label: "work-1",
    number: 2,
    claims: [{ kind: "bot", id: "ada" }],
  },
  {
    label: "work-2",
    number: 3,
    claims: [{ kind: "workspace", id: "ws" }],
  },
];

describe("botPlacement", () => {
  it("keeps an unclaimed bot in the main workspace", () => {
    expect(botPlacement(windows, "main", "grace")).toBe("workspace");
    expect(botPlacement(windows, "work-1", "grace")).toBe("elsewhere");
  });

  it("shows a claimed bot only in the secondary window that owns it", () => {
    expect(botPlacement(windows, "work-1", "ada")).toBe("pane");
    expect(botPlacement(windows, "main", "ada")).toBe("elsewhere");
    expect(botPlacement(windows, "work-2", "ada")).toBe("elsewhere");
  });

  it("returns a bot claimed by main to the workspace", () => {
    const returned: WindowInfo[] = [
      { label: "main", number: 1, claims: [{ kind: "bot", id: "ada" }] },
      { label: "work-1", number: 2, claims: [] },
    ];
    expect(botPlacement(returned, "main", "ada")).toBe("workspace");
    expect(botPlacement(returned, "work-1", "ada")).toBe("elsewhere");
  });
});
