import { useState } from "react";

import { BotMcpSection } from "@/bots/BotMcpSection";
import { BotSkillsSection } from "@/bots/BotSkillsSection";
import { useBotsStore } from "@/bots/bots-store";
import { McpRulesSection } from "@/bots/mcp-approval/McpRulesSection";
import { copy } from "@/ui-copy";

export function BotToolsPanel({ botId }: { botId: string }) {
  const [revision, setRevision] = useState(0);
  const provider = useBotsStore(
    (state) => state.bots?.find((bot) => bot.id === botId)?.provider,
  );
  const providers = copy.bots.providers;
  const name =
    provider === "claude" || provider === "chatgpt" || provider === "grok"
      ? providers[provider]
      : null;
  return (
    <div className="grid min-w-0 gap-4 px-3 pb-4" data-bot-tools={botId}>
      {name && (
        <div className="grid gap-1 pt-3 text-meta text-muted-foreground">
          <p>{copy.bots.mcp.activeEngine(name)}</p>
          <p>{copy.bots.mcp.availability}</p>
        </div>
      )}
      <BotMcpSection
        botId={botId}
        inline
        onChanged={() => setRevision((value) => value + 1)}
      />
      <BotSkillsSection botId={botId} inline />
      <details className="border-t border-border pt-3">
        <summary className="cursor-pointer text-ui font-medium">
          {copy.bots.mcp.permissions}
        </summary>
        <div className="mt-3 grid gap-3">
          <McpRulesSection key={`${botId}:${revision}`} botId={botId} />
        </div>
      </details>
    </div>
  );
}
