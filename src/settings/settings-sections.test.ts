import { describe, expect, it } from "vitest";

import {
  defaultSettingsRoute,
  findSettings,
  SETTINGS_GROUPS,
  settingsRouteFromLink,
} from "@/settings/settings-sections";

describe("settings navigation", () => {
  it("shows terminal appearance first and leaves single-view sections without subtabs", () => {
    expect(defaultSettingsRoute("terminal")).toEqual({
      section: "terminal",
      tab: "appearance",
    });
    expect(defaultSettingsRoute("advanced")).toEqual({ section: "advanced" });
  });

  it("places Updates last in Application and opens it directly from search", () => {
    expect(SETTINGS_GROUPS.at(-1)?.sections).toEqual([
      "system",
      "advanced",
      "updates",
    ]);
    expect(findSettings("check automatically", false)[0]).toMatchObject({
      id: "updates-automatic",
      section: "updates",
      tab: undefined,
    });
  });

  it("keeps Agents setup first and finds the role library from search or a link", () => {
    expect(defaultSettingsRoute("agents")).toEqual({
      section: "agents",
      tab: "setup",
    });
    expect(settingsRouteFromLink("roles")).toEqual({
      section: "agents",
      tab: "roles",
    });
    expect(findSettings("instruções global", false)[0]).toMatchObject({
      id: "settings-agent-roles",
      section: "agents",
      tab: "roles",
    });
  });

  it("opens existing deep links in their grouped locations", () => {
    expect(settingsRouteFromLink("updates")).toEqual({
      section: "updates",
    });
    expect(settingsRouteFromLink("orchestration")).toEqual({
      section: "agents",
      tab: "team",
    });
    expect(settingsRouteFromLink("git")).toEqual({
      section: "projects",
      tab: "git",
    });
    expect(settingsRouteFromLink("toString")).toBeNull();
  });
});

describe("settings search", () => {
  it("ranks an exact setting higher than another whose alias contains the same words", () => {
    expect(findSettings("  Font Size ", false)[0]).toMatchObject({
      id: "terminal-font-size",
      section: "terminal",
      tab: "appearance",
    });
  });

  it("matches Portuguese aliases without requiring accent marks", () => {
    expect(findSettings("pasta dos worktrees", false)[0]?.id).toBe(
      "worktrees-directory",
    );
    expect(findSettings("navegador autorizacao", false)[0]?.id).toBe(
      "browser-agent-access",
    );
  });

  it("excludes platform-specific and nonmatching settings", () => {
    expect(findSettings("macos", false)).toEqual([]);
    expect(findSettings("macos", true)[0]?.id).toBe("terminal-option-as-meta");
    expect(findSettings("no such setting anywhere", false)).toEqual([]);
    expect(findSettings("   ", false)).toEqual([]);
  });
});
