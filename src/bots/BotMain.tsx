import {
  lazy,
  Suspense,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  ActivityIcon,
  SidebarSimpleIcon,
  SlidersHorizontalIcon,
} from "@phosphor-icons/react";
import { toast } from "sonner";

import type { BotSummary, ChannelSummary } from "@/bindings";
import { BotInspectorSplitter } from "@/bots/BotInspectorSplitter";
import { BotAvatar } from "@/bots/BotAvatar";
import { channelWorkOrigin } from "@/bots/activity/activity-model";
import { useWorkAttention } from "@/bots/activity/bot-work-store";
import { useThreadDecisions } from "@/bots/activity/use-thread-decisions";
import { botThread, channelThread } from "@/bots/bot-chat-store";
import {
  botInspectorGeometry,
  useBotInspector,
} from "@/bots/bot-inspector-store";
import {
  selectedBotOf,
  selectedChannelOf,
  shownThreadOf,
  useBotsStore,
} from "@/bots/bots-store";
import { McpApprovalCards } from "@/bots/mcp-approval/McpApprovalList";
import { useMcpApprovals } from "@/bots/mcp-approval/use-mcp-approvals";
import { DotsThreeIcon, XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { cn } from "@/lib/utils";
import { useNavigationStore } from "@/navigation/navigation-store";
import { shortcutLabel } from "@/platform-shortcuts";
import { copy } from "@/ui-copy";

const BotChat = lazy(() =>
  import("@/bots/BotChat").then(({ BotChat }) => ({ default: BotChat })),
);
const ChannelChat = lazy(() =>
  import("@/bots/ChannelChat").then(({ ChannelChat }) => ({
    default: ChannelChat,
  })),
);
const ActivityPanel = lazy(() =>
  import("@/bots/activity/BotActivityPanel").then(({ BotActivityPanel }) => ({
    default: BotActivityPanel,
  })),
);
const BotDetails = lazy(() =>
  import("@/bots/BotDetailsPanel").then(({ BotDetailsPanel }) => ({
    default: BotDetailsPanel,
  })),
);

const text = copy.bots.activity;

export function BotTopBar({
  bot,
  channel,
  threadTitle,
  panelId,
  open,
  needs,
  onToggleSidebar,
  onToggleInspector,
  onSettings,
  followRef,
  menuRef,
}: {
  bot: BotSummary | null;
  channel: ChannelSummary | null;
  threadTitle?: string;
  panelId: string;
  open: boolean;
  needs: number;
  onToggleSidebar: () => void;
  onToggleInspector: () => void;
  onSettings: () => void;
  followRef?: React.Ref<HTMLButtonElement>;
  menuRef?: React.Ref<HTMLButtonElement>;
}) {
  return (
    <header className="flex h-11 shrink-0 items-center gap-2 border-b border-hairline px-2.5">
      <TooltipIconButton
        label={copy.sidebar.toggle}
        shortcut={shortcutLabel("toggleSidebar")}
        onClick={onToggleSidebar}
      >
        <SidebarSimpleIcon />
      </TooltipIconButton>
      {bot || channel ? (
        <>
          <div className="flex min-w-0 flex-1 items-center gap-2">
            {bot ? (
              <BotAvatar name={bot.name} seed={bot.id} color={bot.color} />
            ) : (
              <span aria-hidden="true" className="text-muted-foreground">
                #
              </span>
            )}
            <div className="min-w-0">
              <h1 className="truncate text-ui leading-tight font-medium">
                {bot?.name ?? channel?.name}
              </h1>
              {threadTitle && (
                <p className="truncate text-meta leading-tight text-muted-foreground">
                  {threadTitle}
                </p>
              )}
            </div>
          </div>
          <div className="ml-auto flex shrink-0 items-center gap-1">
            <Button
              ref={followRef}
              variant="ghost"
              size="sm"
              onClick={onToggleInspector}
              aria-label={
                needs
                  ? `${text.follow}: ${text.needsCount(needs)}`
                  : text.follow
              }
              aria-expanded={open}
              aria-controls={open ? panelId : undefined}
              className={cn("gap-1.5", open && "bg-sidebar-accent")}
            >
              <ActivityIcon aria-hidden="true" className="size-4" />
              <span className="max-[480px]:sr-only">{text.follow}</span>
              {needs > 0 && (
                <span
                  aria-hidden="true"
                  className="rounded-full bg-warning/10 px-1.5 text-meta text-warning tabular-nums"
                >
                  {needs}
                </span>
              )}
            </Button>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  ref={menuRef}
                  variant="ghost"
                  size="icon-sm"
                  aria-label={text.menu}
                >
                  <DotsThreeIcon aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem onSelect={onSettings}>
                  <SlidersHorizontalIcon aria-hidden="true" />
                  {text.configuration}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </>
      ) : null}
    </header>
  );
}

export function BotWorkspace({
  onToggleSidebar,
}: {
  onToggleSidebar: () => void;
}) {
  const bot = useBotsStore(selectedBotOf);
  const channel = useBotsStore(selectedChannelOf);
  const bots = useBotsStore((state) => state.bots);
  const threadId = useBotsStore((state) =>
    bot ? shownThreadOf(state, bot.id) : null,
  );
  const threadTitle = useBotsStore((state) =>
    bot
      ? state.threadsByBot[bot.id]?.find((thread) => thread.id === threadId)
          ?.title
      : undefined,
  );
  const thread =
    bot && threadId
      ? botThread(bot.id, threadId)
      : channel
        ? channelThread(channel.id)
        : "";
  const decisions = useThreadDecisions(thread);
  const mcp = useMcpApprovals(bot && threadId ? bot.id : null, {
    kind: "thread",
    id: threadId ?? "",
  });
  const scopes = useMemo(() => {
    if (channel)
      return channel.members.map(
        (member) => [member, channelWorkOrigin(member, channel.id)] as const,
      );
    return bot ? [[bot.id, null] as const] : [];
  }, [bot, channel]);
  const workNeeds = useWorkAttention(scopes);
  const needs = decisions.length + mcp.waiting.length + workNeeds;

  const scope = useRef<HTMLDivElement>(null);
  const followRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLButtonElement>(null);
  const drawerHeading = useRef<HTMLHeadingElement>(null);
  const closeFocus = useRef<string | false | null>(null);
  const panelId = useId();
  const width = useBotInspector((state) => state.workspaceWidth);
  const preferred = useBotInspector((state) => state.preferredWidth);
  const pinned = useBotInspector((state) => state.pinned);
  const drawer = useBotInspector((state) => state.drawer);
  const geometry = botInspectorGeometry(width, preferred);
  const available = Boolean(bot || channel);
  const open = available && (geometry.docked ? pinned : drawer);
  const [settingsFor, setSettingsFor] = useState<string | null>(null);
  const subject = bot
    ? `bot:${bot.id}`
    : channel
      ? `channel:${channel.id}`
      : null;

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

  const panel = open && (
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
      <div className="min-h-0 flex-1">
        <Suspense fallback={null}>
          <ActivityPanel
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
        </Suspense>
      </div>
    </>
  );

  return (
    <div
      ref={scope}
      data-bot-workspace
      className="flex min-h-0 min-w-0 flex-1 flex-col"
    >
      <BotTopBar
        bot={bot}
        channel={channel}
        threadTitle={threadTitle}
        panelId={panelId}
        open={open}
        needs={needs}
        onToggleSidebar={onToggleSidebar}
        onToggleInspector={() => useBotInspector.getState().toggle()}
        onSettings={() => setSettingsFor(subject)}
        followRef={followRef}
        menuRef={menuRef}
      />
      <div className="flex min-h-0 min-w-0 flex-1">
        <div data-bot-chat-area className="relative min-h-0 min-w-0 flex-1">
          {channel ? (
            <Suspense fallback={null}>
              <ChannelChat
                key={channel.id}
                channel={channel}
                bots={bots ?? []}
              />
            </Suspense>
          ) : bot ? (
            <Suspense fallback={null}>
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
            </Suspense>
          ) : (
            <div className="absolute inset-0 flex items-center justify-center px-6 text-center text-ui text-muted-foreground">
              {copy.bots.chat.pickBot}
            </div>
          )}
        </div>
        {geometry.docked && open && (
          <aside
            id={panelId}
            aria-label={text.tab}
            data-bot-inspector="docked"
            className="relative flex min-h-0 shrink-0 flex-col border-l border-sidebar-border bg-sidebar text-sidebar-foreground"
            style={{ width: geometry.width }}
          >
            <BotInspectorSplitter
              id={panelId}
              width={geometry.width}
              max={geometry.max}
            />
            {panel}
          </aside>
        )}
      </div>
      <Sheet
        open={!geometry.docked && open}
        onOpenChange={(next) =>
          !next && useBotInspector.getState().closeDrawer()
        }
      >
        <SheetContent
          id={panelId}
          side="right"
          data-bot-inspector="overlay"
          aria-describedby={undefined}
          className="gap-0 bg-sidebar p-0 text-sidebar-foreground data-[side=right]:w-[min(88vw,22rem)]"
          showCloseButton={false}
          onOpenAutoFocus={(event) => {
            // Focusing the close icon would open its tooltip; Escape should dismiss
            // the drawer on the first press.
            event.preventDefault();
            drawerHeading.current?.focus({ preventScroll: true });
          }}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            const target = closeFocus.current;
            closeFocus.current = null;
            if (typeof target === "string") focusToolApproval(target);
            else if (
              target !== false &&
              !useNavigationStore.getState().drawerOpen
            )
              followRef.current?.focus();
          }}
        >
          <SheetTitle className="sr-only">{text.tab}</SheetTitle>
          {panel}
        </SheetContent>
      </Sheet>
      <Dialog
        open={Boolean(subject && settingsFor === subject)}
        onOpenChange={(next) => !next && setSettingsFor(null)}
      >
        <DialogContent
          className="flex max-h-[85vh] flex-col gap-0 overflow-hidden p-0 sm:max-w-xl"
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            menuRef.current?.focus();
          }}
        >
          <div className="shrink-0 border-b border-border px-4 py-3 pr-12">
            <DialogTitle>{text.configuration}</DialogTitle>
            <DialogDescription className="sr-only">
              {text.configurationHint}
            </DialogDescription>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto">
            <Suspense fallback={null}>
              <BotDetails key={subject} />
            </Suspense>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}
