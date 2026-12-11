import { beforeEach, describe, expect, it } from "vitest";

import {
  botInspectorGeometry,
  useBotInspector,
} from "@/bots/bot-inspector-store";
import { parseLastThreads, shownThreadOf } from "@/bots/bots-store";
import { useRightPanelStore } from "@/right-panel/right-panel-store";

const initial = useBotInspector.getState();

describe("Bots work inspector", () => {
  beforeEach(() => {
    useBotInspector.setState(initial, true);
  });

  it("docks only when the workspace can leave readable room for chat", () => {
    expect(botInspectorGeometry(771, 440).docked).toBe(false);
    expect(botInspectorGeometry(772, 440)).toEqual({
      docked: true,
      max: 272,
      width: 272,
    });
    expect(botInspectorGeometry(850, 440).width).toBe(350);
    expect(botInspectorGeometry(1200, 300).width).toBe(300);
  });

  it("uses an explicit narrow drawer without changing the dock preference", () => {
    const api = useBotInspector.getState();
    api.measure(1050);
    api.toggle();
    expect(useBotInspector.getState().pinned).toBe(true);
    api.measure(600);
    expect(useBotInspector.getState().drawer).toBe(false);
    api.toggle();
    expect(useBotInspector.getState().drawer).toBe(true);
    api.measure(1050);
    expect(useBotInspector.getState()).toMatchObject({
      pinned: true,
      drawer: false,
    });
    api.measure(600);
    expect(useBotInspector.getState().drawer).toBe(false);
  });

  it("does not change the Projects panel when opening and resizing", () => {
    const projects = useRightPanelStore.getState();
    const api = useBotInspector.getState();
    api.measure(1200);
    api.toggle();
    api.resize(391, true);
    expect(useBotInspector.getState().preferredWidth).toBe(391);
    expect(useRightPanelStore.getState()).toBe(projects);
  });

  it("restores a saved conversation only if it actually exists for the selected bot", () => {
    const selectedThreadByBot = parseLastThreads(
      '{"ada":"older","bad":42,"empty":""}',
    );
    expect(selectedThreadByBot).toEqual({ ada: "older" });
    const threads = [
      { id: "newer", title: "Newer", createdAt: 2, updatedAt: 2 },
      { id: "older", title: "Older", createdAt: 1, updatedAt: 1 },
    ];
    expect(
      shownThreadOf(
        { selectedThreadByBot, threadsByBot: { ada: threads } },
        "ada",
      ),
    ).toBe("older");
    expect(
      shownThreadOf(
        { selectedThreadByBot, threadsByBot: { ada: threads.slice(0, 1) } },
        "ada",
      ),
    ).toBe("newer");
  });
});
