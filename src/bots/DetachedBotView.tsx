import {
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  ActivityIcon,
  ArrowBendUpLeftIcon,
  EyeIcon,
  SidebarSimpleIcon,
} from "@phosphor-icons/react";
import { toast } from "sonner";

import type { BotSummary } from "@/bindings";
import { BotActivityPanel } from "@/bots/activity/BotActivityPanel";
import { useWorkAttention } from "@/bots/activity/bot-work-store";
import { useThreadDecisions } from "@/bots/activity/use-thread-decisions";
import { BotChat } from "@/bots/BotChat";
import { botThread } from "@/bots/bot-chat-store";
import { BotAvatar } from "@/bots/BotAvatar";
import {
  botInspectorGeometry,
  useBotInspector,
} from "@/bots/bot-inspector-store";
import { BotInspectorDock } from "@/bots/BotInspectorDock";
import { botPlacement } from "@/bots/bot-window-scope";
import { shownThreadOf, useBotsStore } from "@/bots/bots-store";
import { McpApprovalCards } from "@/bots/mcp-approval/McpApprovalList";
import { useMcpApprovals } from "@/bots/mcp-approval/use-mcp-approvals";
import { XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";
import { MAIN_WINDOW_LABEL } from "@/windows/window-identity";
import { useWindowStore } from "@/windows/window-store";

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
  const decisions = useThreadDecisions(thread);
  const mcp = useMcpApprovals(threadId ? bot.id : null, {
    kind: "thread",
    id: threadId ?? "",
  });
  const scopes = useMemo<readonly (readonly [string, string | null])[]>(
    () => [[bot.id, null]],
    [bot.id],
  );
  const workNeeds = useWorkAttention(scopes);
  const needs = decisions.length + mcp.waiting.length + workNeeds;

  const scope = useRef<HTMLDivElement>(null);
  const followRef = useRef<HTMLButtonElement>(null);
  const drawerHeading = useRef<HTMLHeadingElement>(null);
  const closeFocus = useRef<string | false | null>(null);
  const panelId = useId();
  const width = useBotInspector((state) => state.workspaceWidth);
  const preferred = useBotInspector((state) => state.preferredWidth);
  const pinned = useBotInspector((state) => state.pinned);
  const drawer = useBotInspector((state) => state.drawer);
  const geometry = botInspectorGeometry(width, preferred);
  const open = geometry.docked ? pinned : drawer;
  const [returning, setReturning] = useState(false);

  useLayoutEffect(() => {
    const element = scope.current;
    if (!element) return;
    const measure = () =>
      useBotInspector.getState().measure(element.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => {
      observer.disconnect();
      useBotInspector.getState().closeDrawer();
    };
  }, []);

  function focusToolApproval(id: string) {
    const target = scope.current?.querySelector<HTMLElement>(
      `[data-bot-tool-approval="${CSS.escape(id)}"]`,
    );
    if (target) {
      target.focus({ preventScroll: true });
      target.scrollIntoView({ block: "nearest" });
    } else {
      followRef.current?.focus();
      toast.error(text.unavailableDecision);
    }
  }

  async function showMain() {
    try {
      await useWindowStore.getState().focus(MAIN_WINDOW_LABEL);
    } catch (error) {
      toast.error(copy.windows.showFailed, {
        description: errorMessage(error),
      });
    }
  }

  async function returnToMain() {
    if (returning) return;
    setReturning(true);
    const windows = useWindowStore.getState();
    try {
      await windows.move({ kind: "bot", id: bot.id }, MAIN_WINDOW_LABEL);
      void windows.focus(MAIN_WINDOW_LABEL).catch(() => undefined);
    } catch (error) {
      toast.error(copy.windows.moveFailed, {
        description: errorMessage(error),
      });
      setReturning(false);
    }
  }

  const activity = (
    <BotActivityPanel
      bot={bot}
      channel={null}
      thread={thread}
      decisions={decisions}
      toolApprovals={mcp.waiting}
      onReveal={() => {
        if (!geometry.docked) {
          closeFocus.current = false;
          useBotInspector.getState().closeDrawer();
        }
      }}
      onToolApproval={(id) => {
        if (geometry.docked) focusToolApproval(id);
        else {
          closeFocus.current = id;
          useBotInspector.getState().closeDrawer();
        }
      }}
    />
  );

  const panel = (
    <>
      <div className="flex h-11 shrink-0 items-center justify-between gap-2 border-b border-sidebar-border px-3">
        <div className="flex min-w-0 items-center gap-2">
          <ActivityIcon
            aria-hidden="true"
            className="size-4 shrink-0 text-muted-foreground"
          />
          <h2
            ref={geometry.docked ? undefined : drawerHeading}
            tabIndex={geometry.docked ? undefined : -1}
            className="truncate text-ui font-semibold outline-none"
          >
            {text.tab}
          </h2>
        </div>
        <TooltipIconButton
          label={text.close}
          onClick={() => {
            useBotInspector.getState().toggle();
            if (geometry.docked) followRef.current?.focus();
          }}
        >
          <XIcon />
        </TooltipIconButton>
      </div>
      <div className="min-h-0 flex-1">{activity}</div>
    </>
  );

  return (
    <div
      ref={scope}
      data-detached-bot={bot.id}
      data-bot-workspace
      className="flex min-h-0 min-w-0 flex-1 bg-background text-foreground"
    >
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        <header
          data-bot-top-bar
          className="flex h-11 shrink-0 items-center gap-2 border-b border-hairline px-2.5"
        >
          <BotAvatar name={bot.name} seed={bot.id} color={bot.color} />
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
          <div className="flex shrink-0 items-center gap-1">
            <TooltipIconButton
              label={copy.windows.showMainWindow}
              onClick={() => void showMain()}
            >
              <EyeIcon />
            </TooltipIconButton>
            <TooltipIconButton
              label={copy.windows.returnToMain}
              disabled={returning}
              onClick={() => void returnToMain()}
            >
              <ArrowBendUpLeftIcon />
            </TooltipIconButton>
            <Button
              ref={followRef}
              variant="ghost"
              size="icon-sm"
              onClick={() => useBotInspector.getState().toggle()}
              aria-label={
                needs
                  ? `${text.follow}: ${text.needsCount(needs)}`
                  : text.follow
              }
              aria-expanded={open}
              aria-controls={open ? panelId : undefined}
              className={cn("relative", open && "bg-sidebar-accent")}
            >
              <SidebarSimpleIcon aria-hidden="true" mirrored />
              {needs > 0 && (
                <span
                  aria-hidden="true"
                  className="absolute -top-0.5 -right-0.5 rounded-full bg-warning/10 px-1 text-meta text-warning tabular-nums"
                >
                  {needs}
                </span>
              )}
            </Button>
          </div>
        </header>
        <div data-bot-chat-area className="relative min-h-0 min-w-0 flex-1">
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
        </div>
      </div>
      {geometry.docked && (
        <BotInspectorDock
          id={panelId}
          label={text.tab}
          open={open}
          width={geometry.width}
          max={geometry.max}
        >
          {panel}
        </BotInspectorDock>
      )}
      <Sheet
        open={!geometry.docked && open}
        onOpenChange={(next) =>
          !next && useBotInspector.getState().closeDrawer()
        }
      >
        <SheetContent
          id={geometry.docked ? undefined : panelId}
          side="right"
          data-bot-inspector="overlay"
          aria-describedby={undefined}
          className="gap-0 bg-sidebar p-0 text-sidebar-foreground data-[side=right]:w-[min(88vw,22rem)]"
          showCloseButton={false}
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            drawerHeading.current?.focus({ preventScroll: true });
          }}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            const target = closeFocus.current;
            closeFocus.current = null;
            if (typeof target === "string") focusToolApproval(target);
            else if (target !== false) followRef.current?.focus();
          }}
        >
          <SheetTitle className="sr-only">{text.tab}</SheetTitle>
          {panel}
        </SheetContent>
      </Sheet>
    </div>
  );
}
