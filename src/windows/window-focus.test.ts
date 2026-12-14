import { describe, expect, it } from "vitest";

import { appWindowActive } from "@/windows/window-focus";

describe("appWindowActive", () => {
  it("is active while this window itself has focus", () => {
    expect(
      appWindowActive({
        selfFocused: true,
        selfLabel: "main",
        focusedLabel: null,
        focusedAt: null,
        now: 1000,
      }),
    ).toBe(true);
  });

  it("counts a fresh focus heartbeat from another Lynx window", () => {
    expect(
      appWindowActive({
        selfFocused: false,
        selfLabel: "work-1",
        focusedLabel: "main",
        focusedAt: 5000,
        now: 9000,
      }),
    ).toBe(true);
  });

  it("ignores its own heartbeat and a stale one", () => {
    expect(
      appWindowActive({
        selfFocused: false,
        selfLabel: "main",
        focusedLabel: "main",
        focusedAt: 5000,
        now: 6000,
      }),
    ).toBe(false);
    expect(
      appWindowActive({
        selfFocused: false,
        selfLabel: "work-1",
        focusedLabel: "main",
        focusedAt: 1000,
        now: 9000,
      }),
    ).toBe(false);
    expect(
      appWindowActive({
        selfFocused: false,
        selfLabel: "work-1",
        focusedLabel: null,
        focusedAt: null,
        now: 9000,
      }),
    ).toBe(false);
  });
});
