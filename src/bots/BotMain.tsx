import { lazy, Suspense, useEffect, useMemo, useRef, useState } from "react";
import {
  ChatsCircleIcon,
  EyeIcon,
  PlusIcon,
  SidebarSimpleIcon,
} from "@phosphor-icons/react";
import { toast } from "sonner";

import { TopStripContent } from "@/navigation/TopStrip";
import { commands, type BotSummary, type ChannelSummary } from "@/bindings";
import { LiveBotAvatar } from "@/bots/LiveBotAvatar";
import { channelWorkOrigin } from "@/bots/activity/activity-model";
import { useChatAsks } from "@/bots/activity/use-chat-asks";
import { BotsOverview } from "@/bots/BotsOverview";
import { useWorkAttention } from "@/bots/activity/bot-work-store";
import { useThreadDecisions } from "@/bots/activity/use-thread-decisions";
import { botThread, channelThread } from "@/bots/bot-chat-store";
import { BotWorkArea, BotWorkHeader } from "@/bots/BotWorkArea";
import {
  selectedBotOf,
  isHostBot,
  selectedChannelOf,
  shownThreadOf,
  useBotsStore,
} from "@/bots/bots-store";
import { PrivateChat } from "@/bots/PrivateChat";
import { usePrivateChat } from "@/bots/use-private-chat";
import { McpApprovalCards } from "@/bots/mcp-approval/McpApprovalList";
import { useMcpApprovals } from "@/bots/mcp-approval/use-mcp-approvals";
import { ThreadSidebar } from "@/bots/ThreadSidebar";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { shortcutLabel } from "@/platform-shortcuts";
import { copy } from "@/ui-copy";
import { botTriggers } from "@/ui-copy/bot-triggers";
import { botPlacement } from "@/bots/bot-window-scope";
import { windowScopeCopy } from "@/ui-copy/window-scope";
import { useWorkAreaStore } from "@/work-area/work-area-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { MAIN_WINDOW_LABEL } from "@/windows/window-identity";
import { ownerOfBot } from "@/windows/window-ownership";
import { WindowClaimOwnerBadge } from "@/windows/WindowMenu";
import { useWindowStore } from "@/windows/window-store";

const BotChat = lazy(() =>
  import("@/bots/BotChat").then(({ BotChat }) => ({ default: BotChat })),
);
const ChannelChat = lazy(() =>
  import("@/bots/ChannelChat").then(({ ChannelChat }) => ({
    default: ChannelChat,
  })),
);
const BotDetails = lazy(() =>
  import("@/bots/BotDetailsPanel").then(({ BotDetailsPanel }) => ({
    default: BotDetailsPanel,
  })),
);

const BotTriggerSettings = lazy(() =>
  import("@/bots/triggers/BotTriggerSettings").then(
    ({ BotTriggerSettings }) => ({
      default: BotTriggerSettings,
    }),
  ),
);

const text = copy.bots.activity;

export function BotTopBar({
  bot,
  channel,
  threadTitle,
  projectContext,
  needs,
  onToggleSidebar,
  onSettings,
  menuRef,
}: {
  bot: BotSummary | null;
  channel: ChannelSummary | null;
  threadTitle?: string;
  projectContext?: string;
  needs: number;
  onToggleSidebar: () => void;
  onSettings: () => void;
  menuRef?: React.Ref<HTMLButtonElement>;
}) {
  return (
    <header data-bot-top-bar className="flex min-w-0 flex-1 items-center gap-2">
      <TooltipIconButton
        label={copy.sidebar.toggle}
        shortcut={shortcutLabel("toggleSidebar")}
        className="min-[581px]:hidden"
        onClick={onToggleSidebar}
      >
        <SidebarSimpleIcon />
      </TooltipIconButton>
      {bot || channel ? (
        <>
          <button
            ref={menuRef}
            type="button"
            onClick={onSettings}
            aria-label={`${text.configuration}: ${bot?.name ?? channel?.name}`}
            className="flex h-7 min-w-0 items-center gap-2 rounded-md bg-muted px-2 text-left outline-none hover:bg-muted/70 focus-visible:ring-2 focus-visible:ring-ring"
          >
            {bot ? (
              <LiveBotAvatar name={bot.name} seed={bot.id} color={bot.color} />
            ) : (
              <span aria-hidden="true" className="text-muted-foreground">
                #
              </span>
            )}
            <div className="flex min-w-0 items-baseline gap-2">
              <h1 className="truncate text-ui leading-tight font-medium">
                {bot?.name ?? channel?.name}
              </h1>
              {threadTitle && (
                <p className="truncate text-meta leading-tight text-muted-foreground">
                  {threadTitle}
                </p>
              )}
            </div>
          </button>
          {bot && <ThreadMenu bot={bot} />}
          {bot && <WindowClaimOwnerBadge claim={{ kind: "bot", id: bot.id }} />}
          {bot && projectContext && (
            <span
              data-bot-project-context
              className="hidden max-w-36 truncate rounded-md bg-sidebar-accent px-2 py-1 text-meta text-muted-foreground min-[760px]:inline"
              title={text.projectContext(projectContext)}
            >
              {text.projectContext(projectContext)}
            </span>
          )}
          <BotWorkHeader
            bot={bot !== null && !isHostBot(bot.id)}
            needs={needs}
          />
        </>
      ) : null}
    </header>
  );
}

/** The bot's other conversations. They live only here, inside the bot. */
function ThreadMenu({ bot }: { bot: BotSummary }) {
  const [open, setOpen] = useState(false);
  const threads = copy.bots.threads;
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <TooltipIconButton label={threads.title}>
          <ChatsCircleIcon />
        </TooltipIconButton>
      </PopoverTrigger>
      <PopoverContent align="start" className="w-72 p-0">
        <div className="flex items-center justify-between gap-2 px-3 py-1.5">
          <h2 className="text-meta font-medium text-muted-foreground">
            {threads.title}
          </h2>
          <Button
            variant="ghost"
            size="xs"
            onClick={() => {
              setOpen(false);
              void useBotsStore
                .getState()
                .createThread(bot.id)
                .catch((error: unknown) =>
                  toast.error(threads.createFailed, {
                    description: errorMessage(error),
                  }),
                );
            }}
          >
            <PlusIcon />
            {threads.newThread}
          </Button>
        </div>
        <ThreadSidebar bot={bot} searchable onPicked={() => setOpen(false)} />
      </PopoverContent>
    </Popover>
  );
}

/** Where the conversation and the work area sit, which the workspace frame decides. */
export interface BotFrame {
  center: string;
  /** Whether the work area is on screen, also while it closes. */
  area: boolean;
  closing: boolean;
}

export function BotWorkspace({
  onToggleSidebar,
  frame,
}: {
  onToggleSidebar: () => void;
  frame: BotFrame;
}) {
  const bot = useBotsStore(selectedBotOf);
  const windows = useWindowStore((state) => state.windows);
  const windowLabel = useWindowStore((state) => state.label);
  if (bot && botPlacement(windows, windowLabel, bot.id) !== "workspace")
    return (
      <div data-workspace-center className={frame.center}>
        <BotElsewhere botId={bot.id} owner={ownerOfBot(windows, bot.id)} />
      </div>
    );
  return (
    <BotWorkspaceContent onToggleSidebar={onToggleSidebar} frame={frame} />
  );
}

/** The selected bot lives in another window; this one points at it instead of opening a second chat. */
function BotElsewhere({ botId, owner }: { botId: string; owner: string }) {
  const bot = useBotsStore(
    (state) => state.bots?.find((item) => item.id === botId) ?? null,
  );
  const windows = useWindowStore((state) => state.windows);
  const number = windows.find((window) => window.label === owner)?.number;
  const actionLabel =
    owner === MAIN_WINDOW_LABEL
      ? copy.windows.showMainWindow
      : number !== undefined
        ? copy.windows.showWindow(number)
        : copy.windows.showWindowLabel(owner);
  const description = windowScopeCopy.inWindow(number, owner);
  if (!bot) return null;
  return (
    <div
      data-bot-workspace
      data-bot-elsewhere={owner}
      className="flex min-h-0 min-w-0 flex-1 flex-col items-center justify-center gap-3 px-6 text-center"
    >
      <LiveBotAvatar
        name={bot.name}
        seed={bot.id}
        color={bot.color}
        size="lg"
      />
      <div className="grid gap-1">
        <h1 className="text-ui font-medium">{bot.name}</h1>
        <p className="text-meta text-muted-foreground">{description}</p>
      </div>
      <Button
        variant="outline"
        size="sm"
        onClick={() => {
          void useWindowStore
            .getState()
            .focus(owner)
            .catch((error: unknown) =>
              toast.error(copy.windows.showFailed, {
                description: errorMessage(error),
              }),
            );
        }}
      >
        <EyeIcon aria-hidden="true" />
        {actionLabel}
      </Button>
    </div>
  );
}

function BotWorkspaceContent({
  onToggleSidebar,
  frame,
}: {
  onToggleSidebar: () => void;
  frame: BotFrame;
}) {
  const bot = useBotsStore(selectedBotOf);
  const channel = useBotsStore(selectedChannelOf);
  const bots = useBotsStore((state) => state.bots);
  const threadId = useBotsStore((state) =>
    bot ? shownThreadOf(state, bot.id) : null,
  );
  // The main conversation is the bot itself; only another one is named.
  const threadTitle = useBotsStore((state) => {
    if (!bot) return undefined;
    const shown = state.threadsByBot[bot.id]?.find(
      (thread) => thread.id === threadId,
    );
    return shown?.main ? undefined : shown?.title;
  });
  const thread =
    bot && threadId
      ? botThread(bot.id, threadId)
      : channel
        ? channelThread(channel.id)
        : "";
  const privatePair = usePrivateChat(thread);
  const decisions = useThreadDecisions(thread);
  // A host's bot has Work beside its conversation, and none of the other views yet.
  const onHost = bot !== null && isHostBot(bot.id);
  const mcp = useMcpApprovals(bot && threadId && !onHost ? bot.id : null, {
    kind: "thread",
    id: threadId ?? "",
  });
  // Scopes hang on the stable ids, not on the bot/channel objects: any bots
  // load() replaces their identity, and re-observing would flicker the badge.
  const botScopeId = bot?.id ?? null;
  const channelScopeId = channel?.id ?? null;
  const channelMembersKey = channel?.members.join("\n") ?? "";
  const scopes = useMemo(() => {
    if (channelScopeId)
      return (channelMembersKey ? channelMembersKey.split("\n") : []).map(
        (member) =>
          [member, channelWorkOrigin(member, channelScopeId)] as const,
      );
    return botScopeId ? [[botScopeId, null] as const] : [];
  }, [botScopeId, channelScopeId, channelMembersKey]);
  const workNeeds = useWorkAttention(scopes);
  const asks = useChatAsks(thread);
  const needs = decisions.length + mcp.waiting.length + asks.length + workNeeds;

  const triggersOpener = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLButtonElement>(null);
  const available = Boolean(bot || channel);
  const [settingsFor, setSettingsFor] = useState<string | null>(null);
  const [triggersFor, setTriggersFor] = useState<string | null>(null);
  const settingsBody = useRef<HTMLDivElement>(null);
  const botId = bot?.id;
  const [boundProject, setBoundProject] = useState<{
    botId: string;
    projectId: string | null;
  } | null>(null);
  const projectContext = useWorkspaceStore((state) => {
    if (!botId || boundProject?.botId !== botId) return undefined;
    return state.repos.find(
      (repo) => !repo.missing && repo.id === boundProject.projectId,
    )?.name;
  });

  useEffect(() => {
    if (!botId || isHostBot(botId) || settingsFor) return;
    let active = true;
    void unwrap(commands.botsDefaultProject(botId)).then(
      (projectId) => {
        if (active) setBoundProject({ botId, projectId });
      },
      () => {
        if (active) setBoundProject({ botId, projectId: null });
      },
    );
    return () => {
      active = false;
    };
  }, [botId, settingsFor]);
  const subject = bot
    ? `bot:${bot.id}`
    : channel
      ? `channel:${channel.id}`
      : null;
  const showingTriggers = !!bot && !!subject && triggersFor === subject;

  function backFromTriggers() {
    setTriggersFor(null);
    requestAnimationFrame(() =>
      settingsBody.current
        ?.querySelector<HTMLElement>("[data-bot-trigger-entry] button")
        ?.focus(),
    );
  }

  /** Narrow, the area lies over the conversation and has to give way to what it points at. */
  function uncover() {
    const width = document.querySelector("[data-workspace-frame]")?.clientWidth;
    if (width !== undefined && width <= 936)
      useWorkAreaStore.getState().setOpen(false);
  }

  function focusToolApproval(id: string) {
    uncover();
    requestAnimationFrame(() => {
      const target = document.querySelector<HTMLElement>(
        `[data-bot-tool-approval="${CSS.escape(id)}"]`,
      );
      if (target) {
        target.focus({ preventScroll: true });
        target.scrollIntoView({ block: "nearest" });
      } else {
        toast.error(text.unavailableDecision);
      }
    });
  }

  return (
    <>
      <div data-workspace-center data-bot-workspace className={frame.center}>
        <TopStripContent slot="page">
          <BotTopBar
            bot={bot}
            channel={channel}
            threadTitle={threadTitle}
            projectContext={projectContext}
            needs={needs}
            onToggleSidebar={onToggleSidebar}
            onSettings={() => setSettingsFor(subject)}
            menuRef={menuRef}
          />
        </TopStripContent>
        <div data-bot-chat-area className="relative min-h-0 min-w-0 flex-1">
          {privatePair ? (
            <PrivateChat key={privatePair} pair={privatePair} />
          ) : channel ? (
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
            <BotsOverview />
          )}
        </div>
      </div>
      {frame.area && available && (
        <BotWorkArea
          bot={onHost ? null : (bot?.id ?? null)}
          closing={frame.closing}
          activity={{
            thread,
            decisions,
            toolApprovals: mcp.waiting,
            onReveal: uncover,
            onToolApproval: focusToolApproval,
          }}
          onTriggers={(button) => {
            triggersOpener.current = button;
            setSettingsFor(subject);
            setTriggersFor(subject);
          }}
        />
      )}
      <Dialog
        open={Boolean(subject && settingsFor === subject)}
        onOpenChange={(next) => {
          if (!next) {
            setSettingsFor(null);
            setTriggersFor(null);
          }
        }}
      >
        <DialogContent
          className="flex max-h-[min(85dvh,48rem)] flex-col gap-0 overflow-hidden p-0 sm:max-w-xl"
          onEscapeKeyDown={(event) => {
            if (showingTriggers) {
              event.preventDefault();
              if (
                event.target instanceof Element &&
                event.target.closest("[data-trigger-skill-menu-open]")
              )
                return;
              backFromTriggers();
            }
          }}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            const opener = triggersOpener.current;
            triggersOpener.current = null;
            (opener?.isConnected ? opener : menuRef.current)?.focus();
          }}
        >
          {showingTriggers && bot ? (
            <Suspense
              fallback={
                <div className="px-4 py-3">
                  <DialogTitle>{botTriggers.title}</DialogTitle>
                  <DialogDescription>{botTriggers.loading}</DialogDescription>
                </div>
              }
            >
              <BotTriggerSettings
                key={bot.id}
                botId={bot.id}
                onBack={backFromTriggers}
              />
            </Suspense>
          ) : (
            <div className="shrink-0 border-b border-border px-4 py-3 pr-12">
              <DialogTitle>{text.configuration}</DialogTitle>
              <DialogDescription className="sr-only">
                {text.configurationHint}
              </DialogDescription>
            </div>
          )}
          <div
            ref={settingsBody}
            className={
              showingTriggers ? "hidden" : "min-h-0 flex-1 overflow-y-auto"
            }
          >
            <Suspense fallback={null}>
              <BotDetails
                key={subject}
                onOpenTriggers={() => setTriggersFor(subject)}
              />
            </Suspense>
          </div>
        </DialogContent>
      </Dialog>
    </>
  );
}
