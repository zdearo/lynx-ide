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
  provider: "claude",
  model: null,
  team: null,
};
const channel: ChannelSummary = { id: "dev", name: "dev", members: ["ada"] };

function toolbar(
  pickedBot: BotSummary | null,
  pickedChannel: ChannelSummary | null,
  open = false,
  needs = 0,
) {
  return renderToStaticMarkup(
    createElement(
      TooltipProvider,
      null,
      createElement(BotTopBar, {
        bot: pickedBot,
        channel: pickedChannel,
        threadTitle: pickedBot ? "The active conversation" : undefined,
        panelId: "work-inspector",
        open,
        needs,
        onToggleSidebar: () => {},
        onToggleInspector: () => {},
        onSettings: () => {},
      }),
    ),
  );
}

describe("BotTopBar", () => {
  it("keeps navigation, one work toggle and the name as Configuration instead of Bots tabs", () => {
    const markup = toolbar(bot, null);
    expect(markup).toContain(`aria-label="${copy.sidebar.toggle}"`);
    expect(markup).toContain("The active conversation");
    expect(markup).toContain('aria-label="Follow work" aria-expanded="false"');
    expect(markup).toContain('aria-label="Configuration: ');
    expect(markup).not.toContain('aria-label="More options"');
    expect(markup).not.toContain('aria-label="Conversations"');
    expect(markup).not.toContain('aria-label="Configuration"');
    expect(markup).not.toContain('aria-label="Bot browser"');
  });

  it("exposes the actionable count and the currently open panel", () => {
    const markup = toolbar(bot, null, true, 2);
    expect(markup).toContain('aria-label="Follow work: 2 need your attention"');
    expect(markup).toContain(
      'aria-expanded="true" aria-controls="work-inspector"',
    );
  });

  it("keeps the same controls for channels and hides them without a subject", () => {
    expect(toolbar(null, channel)).toContain('aria-label="Follow work"');
    expect(toolbar(null, null)).not.toContain('aria-label="Follow work"');
  });
});
