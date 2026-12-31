import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { BotSummary, ChannelSummary } from "@/bindings";
import { BotTopBar } from "@/bots/BotMain";
import { TooltipProvider } from "@/components/ui/tooltip";
import { copy } from "@/ui-copy";

const bot: BotSummary = {
  id: "ada",
  name: "Ada",
  color: "sky",
  face: null,
  provider: "claude",
  model: null,
  team: null,
};
const channel: ChannelSummary = { id: "dev", name: "dev", members: ["ada"] };

function toolbar(
  pickedBot: BotSummary | null,
  pickedChannel: ChannelSummary | null,
  needs = 0,
) {
  return renderToStaticMarkup(
    createElement(
      TooltipProvider,
      null,
      createElement(BotTopBar, {
        bot: pickedBot,
        channel: pickedChannel,
        threadTitle: pickedBot ? "Another conversation" : undefined,
        needs,
        onToggleSidebar: () => {},
        onSettings: () => {},
      }),
    ),
  );
}

const views = [
  copy.bots.activity.tab,
  copy.bots.activity.files,
  copy.bots.activity.connections,
  copy.rightPanel.browser.tab,
];

describe("BotTopBar", () => {
  it("keeps the threads inside the bot and the work area's views beside them", () => {
    const markup = toolbar(bot, null);
    expect(markup).toContain(`aria-label="${copy.sidebar.toggle}"`);
    expect(markup).toContain("Another conversation");
    expect(markup).toContain(`aria-label="${copy.bots.threads.title}"`);
    expect(markup).toContain('aria-label="Configuration: ');
    for (const view of views) expect(markup).toContain(`aria-label="${view}"`);
  });

  it("counts what needs the person on Work", () => {
    expect(toolbar(bot, null, 2)).toContain(
      'aria-label="Work: 2 need your attention"',
    );
  });

  it("gives a channel only Work, and nothing without a subject", () => {
    const markup = toolbar(null, channel);
    expect(markup).toContain(`aria-label="${copy.bots.activity.tab}"`);
    expect(markup).not.toContain(`aria-label="${copy.bots.activity.files}"`);
    expect(toolbar(null, null)).not.toContain('aria-pressed="');
  });
});
