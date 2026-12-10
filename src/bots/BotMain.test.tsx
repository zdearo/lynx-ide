import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";

import type { BotSummary, ChannelSummary } from "@/bindings";
import { BotTopBar } from "@/bots/BotMain";
import { useBotsStore } from "@/bots/bots-store";
import { TooltipProvider } from "@/components/ui/tooltip";
import { copy } from "@/ui-copy";

const bot: BotSummary = {
  id: "ada",
  name: "Ada",
  color: "sky",
  provider: "claude",
  model: null,
  team: null,
};

const channel: ChannelSummary = {
  id: "dev",
  name: "dev",
  members: ["ada"],
};

const initialBots = useBotsStore.getState();

function renderTopBar(
  pickedBot: BotSummary | null,
  pickedChannel: ChannelSummary | null,
  state: {
    rightPanelOpen?: boolean;
    activeRightPanelTab?:
      "bot-details" | "bot-agents" | "bot-conversations" | "bot-browser" | null;
  } = {},
) {
  return renderToStaticMarkup(
    createElement(
      TooltipProvider,
      null,
      createElement(BotTopBar, {
        bot: pickedBot,
        channel: pickedChannel,
        rightPanelOpen: state.rightPanelOpen ?? false,
        activeRightPanelTab: state.activeRightPanelTab ?? null,
        onToggleSidebar: () => undefined,
      }),
    ),
  );
}

describe("BotTopBar", () => {
  beforeEach(() => {
    useBotsStore.setState(
      { ...initialBots, threadsOpen: true, bots: [bot], channels: [channel] },
      true,
    );
  });

  it("keeps the main sidebar toggle and a single Conversations section", () => {
    const markup = renderTopBar(bot, null);

    expect(markup).toContain(`aria-label="${copy.sidebar.toggle}"`);
    expect(markup).toContain(
      `aria-label="${copy.bots.activity.conversations}"`,
    );
    expect(markup).toContain(
      `aria-label="${copy.bots.activity.configuration}"`,
    );
    expect(markup).toContain(`aria-label="${copy.bots.activity.tab}"`);
    expect(markup).toContain(`aria-label="${copy.bots.browser.tab}"`);
    expect(markup).not.toContain(`aria-label="${copy.rightPanel.toggle}"`);
  });

  it("marks no section pressed while the panel is closed", () => {
    const markup = renderTopBar(bot, null, {
      rightPanelOpen: false,
      activeRightPanelTab: "bot-agents",
    });

    expect(markup.match(/aria-pressed="false"/g)).toHaveLength(4);
    expect(markup).not.toContain("bg-sidebar-accent");
  });

  it("marks the open section pressed", () => {
    const markup = renderTopBar(bot, null, {
      rightPanelOpen: true,
      activeRightPanelTab: "bot-agents",
    });
    const agents = markup.slice(markup.indexOf(copy.bots.activity.tab));

    expect(agents).toContain('aria-pressed="true"');
    expect(markup).toContain("bg-sidebar-accent");
  });

  it("marks details pressed when it is the effective open section", () => {
    const markup = renderTopBar(bot, null, {
      rightPanelOpen: true,
      activeRightPanelTab: "bot-details",
    });
    const details = markup.slice(
      markup.indexOf(copy.bots.activity.configuration),
    );

    expect(details).toContain('aria-pressed="true"');
  });

  it("shows activity and configuration for a channel", () => {
    const markup = renderTopBar(null, channel, {
      rightPanelOpen: true,
      activeRightPanelTab: "bot-details",
    });

    expect(markup).toContain(
      `aria-label="${copy.bots.activity.configuration}"`,
    );
    expect(markup).toContain(`aria-label="${copy.bots.activity.tab}"`);
    expect(markup).not.toContain(`aria-label="${copy.bots.browser.tab}"`);
  });

  it("shows only details with nothing picked", () => {
    const markup = renderTopBar(null, null);

    expect(markup).toContain(
      `aria-label="${copy.bots.activity.configuration}"`,
    );
    expect(markup).not.toContain(`aria-label="${copy.bots.activity.tab}"`);
    expect(markup).not.toContain(`aria-label="${copy.bots.browser.tab}"`);
  });
});
