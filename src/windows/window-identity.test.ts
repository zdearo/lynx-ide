import { afterEach, describe, expect, it, vi } from "vitest";

import {
  isAppWindowLabel,
  isMainWindowLabel,
  isWorkWindowLabel,
  windowLabelFromEnvironment,
} from "@/windows/window-identity";

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("window labels", () => {
  it("distinguishes main, work and browser windows", () => {
    expect(isMainWindowLabel("main")).toBe(true);
    expect(isMainWindowLabel("work-123")).toBe(false);
    expect(isWorkWindowLabel("work-1234-abcd")).toBe(true);
    expect(isWorkWindowLabel("work-")).toBe(false);
    expect(isWorkWindowLabel("browser")).toBe(false);
    expect(isAppWindowLabel("main")).toBe(true);
    expect(isAppWindowLabel("work-abc")).toBe(true);
    expect(isAppWindowLabel("browser")).toBe(false);
    expect(isAppWindowLabel("browser-page-1")).toBe(false);
  });

  it("reads the window label from the query string first", () => {
    vi.stubGlobal("window", {
      location: { search: "?window=work-abc&mock=full" },
    });
    expect(windowLabelFromEnvironment()).toBe("work-abc");
  });

  it("ignores a browser query and falls back to main", () => {
    vi.stubGlobal("window", { location: { search: "?window=browser" } });
    expect(windowLabelFromEnvironment()).toBe("main");
  });

  it("reads the label Tauri stores on the current window", () => {
    vi.stubGlobal("window", {
      location: { search: "" },
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: "work-42" } },
      },
    });
    expect(windowLabelFromEnvironment()).toBe("work-42");
  });

  it("returns main outside a window", () => {
    expect(windowLabelFromEnvironment()).toBe("main");
  });
});
