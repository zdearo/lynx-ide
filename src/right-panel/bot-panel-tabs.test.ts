import { describe, expect, it } from "vitest";

import {
  effectiveBotPanelTab,
  visibleBotPanelTabs,
} from "@/right-panel/bot-panel-tabs";

describe("visibleBotPanelTabs", () => {
  it("shows all three sections for a picked bot", () => {
    expect(visibleBotPanelTabs(true, false).map((tab) => tab.id)).toEqual([
      "bot-details",
      "bot-agents",
      "bot-browser",
    ]);
  });

  it("shows only details for a picked channel", () => {
    expect(visibleBotPanelTabs(false, true).map((tab) => tab.id)).toEqual([
      "bot-details",
    ]);
  });

  it("shows only details with nothing picked", () => {
    expect(visibleBotPanelTabs(false, false).map((tab) => tab.id)).toEqual([
      "bot-details",
    ]);
  });
});

describe("effectiveBotPanelTab", () => {
  it("keeps a visible remembered tab", () => {
    const tabs = visibleBotPanelTabs(true, false);

    expect(effectiveBotPanelTab(tabs, "bot-agents")?.id).toBe("bot-agents");
  });

  it("falls back to the first visible tab for another view's tab", () => {
    const tabs = visibleBotPanelTabs(true, false);

    expect(effectiveBotPanelTab(tabs, "files")?.id).toBe("bot-details");
  });

  it("falls back to details when a channel replaces a bot", () => {
    const tabs = visibleBotPanelTabs(false, true);

    expect(effectiveBotPanelTab(tabs, "bot-agents")?.id).toBe("bot-details");
  });
});
