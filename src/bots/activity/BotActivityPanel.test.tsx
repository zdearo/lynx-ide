import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { BotSummary } from "@/bindings";
import { BotActivityPanel } from "@/bots/activity/BotActivityPanel";
import { useBotsStore } from "@/bots/bots-store";

// React SSR reads Zustand's getInitialState; the test sets state through setState.
vi.mock("@/bots/bots-store", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/bots/bots-store")>();
  function useBotsStoreForSsr<T>(
    selector: (state: ReturnType<typeof actual.useBotsStore.getState>) => T,
  ): T {
    return selector(actual.useBotsStore.getState());
  }
  Object.assign(useBotsStoreForSsr, actual.useBotsStore);
  return { ...actual, useBotsStore: useBotsStoreForSsr };
});
vi.mock("@/bots/activity/BotWorkList", async () => {
  const { createElement: element } = await import("react");
  return {
    BotWorkList: ({ bot }: { bot: BotSummary }) =>
      element("span", null, bot.name),
  };
});
vi.mock("@/bots/activity/BackgroundCommandList", () => ({
  CommandsList: () => null,
}));
vi.mock("@/bots/connections/BotConnectionActivity", () => ({
  BotConnectionActivity: () => null,
}));
vi.mock("@/bots/triggers/BotTriggerActivity", () => ({
  BotTriggerActivity: () => null,
}));

const ada: BotSummary = {
  id: "ada",
  name: "Ada",
  color: "sky",
  face: null,
  provider: "claude",
  model: null,
  team: null,
};
const grace: BotSummary = {
  id: "grace",
  name: "Grace",
  color: "amber",
  face: null,
  provider: "claude",
  model: null,
  team: null,
};

function panel(props: { bot?: BotSummary | null; channel?: null }): string {
  return renderToStaticMarkup(
    createElement(BotActivityPanel, {
      thread: "bot:ada:thread-1",
      decisions: [],
      toolApprovals: [],
      onReveal: () => {},
      onToolApproval: () => {},
      ...props,
    }),
  );
}

beforeEach(() => {
  useBotsStore.setState({
    bots: [ada, grace],
    selectedId: "grace",
    selectedChannelId: null,
    channels: null,
    threadsByBot: {},
    selectedThreadByBot: {},
  });
});

describe("BotActivityPanel", () => {
  it("uses the explicit bot of a detached pane instead of the window's picked bot", () => {
    const markup = panel({ bot: ada, channel: null });
    expect(markup).toContain("Ada");
    expect(markup).not.toContain("Grace");
  });

  it("keeps using the picked bot in the main workspace", () => {
    const markup = panel({});
    expect(markup).toContain("Grace");
    expect(markup).not.toContain("Ada");
  });
});
