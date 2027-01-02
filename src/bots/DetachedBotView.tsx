import { useEffect, useMemo } from "react";
import { PlusIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import type { BotSummary } from "@/bindings";
import { useWorkAttention } from "@/bots/activity/bot-work-store";
import { useChatAsks } from "@/bots/activity/use-chat-asks";
import { useThreadDecisions } from "@/bots/activity/use-thread-decisions";
import { BotChat } from "@/bots/BotChat";
import { botThread } from "@/bots/bot-chat-store";
import { LiveBotAvatar } from "@/bots/LiveBotAvatar";
import { BotWorkArea, BotWorkHeader } from "@/bots/BotWorkArea";
import { botPlacement } from "@/bots/bot-window-scope";
import { shownThreadOf, isHostBot, useBotsStore } from "@/bots/bots-store";
import { ThreadSidebar } from "@/bots/ThreadSidebar";
import { PrivateChat } from "@/bots/PrivateChat";
import { usePrivateChat } from "@/bots/use-private-chat";
import { McpApprovalCards } from "@/bots/mcp-approval/McpApprovalList";
import { useMcpApprovals } from "@/bots/mcp-approval/use-mcp-approvals";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";
import { windowScopeCopy } from "@/ui-copy/window-scope";
import { useWindowStore } from "@/windows/window-store";
import { useWorkAreaStore } from "@/work-area/work-area-store";
import { centerClass } from "@/work-area/WorkArea";

/**
 * A bot claimed by a secondary window: the same conversation and worker activity as the workspace,
 * mounted only by the window that owns it. A bot in another window renders nothing here.
 */
export function DetachedBotView({ botId }: { botId: string }) {
  const bots = useBotsStore((state) => state.bots);
  const bot = useBotsStore(
    (state) => state.bots?.find((item) => item.id === botId) ?? null,
  );
  const load = useBotsStore((state) => state.load);
  const windows = useWindowStore((state) => state.windows);
  const label = useWindowStore((state) => state.label);
  const placement = botPlacement(windows, label, botId);

  useEffect(() => {
    void load().catch((error: unknown) =>
      toast.error(copy.bots.loadFailed, { description: errorMessage(error) }),
    );
  }, [load]);

  if (!bot || placement !== "pane") {
    return (
      <div
        data-detached-bot={botId}
        className="size-full bg-background"
        aria-busy={bots === null || placement !== "pane"}
      />
    );
  }
  return <DetachedBotRoom key={bot.id} bot={bot} />;
}

function DetachedBotRoom({ bot }: { bot: BotSummary }) {
  const text = copy.bots.activity;
  const threadId = useBotsStore((state) => shownThreadOf(state, bot.id));
  const threadTitle = useBotsStore(
    (state) =>
      state.threadsByBot[bot.id]?.find((thread) => thread.id === threadId)
        ?.title,
  );
  const thread = threadId ? botThread(bot.id, threadId) : "";
  const privatePair = usePrivateChat(thread);
  const decisions = useThreadDecisions(thread);
  const mcp = useMcpApprovals(threadId && !isHostBot(bot.id) ? bot.id : null, {
    kind: "thread",
    id: threadId ?? "",
  });
  const scopes = useMemo<readonly (readonly [string, string | null])[]>(
    () => [[bot.id, null]],
    [bot.id],
  );
  const workNeeds = useWorkAttention(scopes);
  const asks = useChatAsks(thread);
  const needs = decisions.length + mcp.waiting.length + asks.length + workNeeds;

  const open = useWorkAreaStore((state) => state.open);
  const chatWidth = useWorkAreaStore((state) => state.chatWidth);

  function focusToolApproval(id: string) {
    const target = document.querySelector<HTMLElement>(
      `[data-bot-tool-approval="${CSS.escape(id)}"]`,
    );
    if (target) {
      target.focus({ preventScroll: true });
      target.scrollIntoView({ block: "nearest" });
    } else {
      toast.error(text.unavailableDecision);
    }
  }

  return (
    <div
      data-detached-bot={bot.id}
      data-bot-workspace
      className="flex min-h-0 min-w-0 flex-1 bg-background text-foreground"
    >
      <aside className="flex w-60 shrink-0 flex-col bg-sidebar text-sidebar-foreground max-[760px]:hidden">
        <div className="flex h-12 shrink-0 items-center justify-between px-3">
          <h2 className="text-ui font-medium">{windowScopeCopy.threads}</h2>
          <TooltipIconButton
            label={copy.bots.threads.newThread}
            onClick={() =>
              void useBotsStore
                .getState()
                .createThread(bot.id)
                .catch((error: unknown) =>
                  toast.error(copy.bots.threads.createFailed, {
                    description: errorMessage(error),
                  }),
                )
            }
          >
            <PlusIcon />
          </TooltipIconButton>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto">
          <ThreadSidebar bot={bot} />
        </div>
      </aside>
      <div
        data-workspace-frame
        style={{ "--chat-width": `${chatWidth}px` } as React.CSSProperties}
        className="@container relative flex min-h-0 min-w-0 flex-1 gap-1.5"
      >
        <div data-workspace-center className={centerClass(open, false)}>
          <header
            data-bot-top-bar
            className="flex h-12 shrink-0 items-center gap-2 px-2.5"
          >
            <LiveBotAvatar name={bot.name} seed={bot.id} color={bot.color} />
            <div className="min-w-0 flex-1">
              <h1 className="truncate text-ui leading-tight font-medium">
                {bot.name}
              </h1>
              {threadTitle && (
                <p className="truncate text-meta leading-tight text-muted-foreground">
                  {threadTitle}
                </p>
              )}
            </div>
            <BotWorkHeader bot={false} needs={needs} />
          </header>
          <div data-bot-chat-area className="relative min-h-0 min-w-0 flex-1">
            {privatePair ? (
              <PrivateChat key={privatePair} pair={privatePair} />
            ) : (
              <BotChat
                key={bot.id}
                bot={bot}
                wideReplies
                approvals={
                  <McpApprovalCards
                    waiting={mcp.waiting}
                    busy={mcp.busy}
                    error={mcp.error}
                    onAnswer={mcp.answer}
                    className="max-h-[min(9rem,35%)] shrink-0 overflow-y-auto px-6 pt-2"
                  />
                }
              />
            )}
          </div>
        </div>
        {open && (
          <BotWorkArea
            bot={null}
            activity={{
              bot,
              channel: null,
              thread,
              decisions,
              toolApprovals: mcp.waiting,
              onReveal: () => undefined,
              onToolApproval: focusToolApproval,
            }}
          />
        )}
      </div>
    </div>
  );
}
