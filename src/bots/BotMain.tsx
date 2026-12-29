import {
  lazy,
  Suspense,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  ActivityIcon,
  EyeIcon,
  FolderSimpleIcon,
  PlugsConnectedIcon,
  SidebarSimpleIcon,
  ToolboxIcon,
} from "@phosphor-icons/react";
import { toast } from "sonner";

import { TopStripContent } from "@/navigation/TopStrip";
import { commands, type BotSummary, type ChannelSummary } from "@/bindings";
import { BotInspectorDock } from "@/bots/BotInspectorDock";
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
import { XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { cn } from "@/lib/utils";
import { useNavigationStore } from "@/navigation/navigation-store";
import { shortcutLabel } from "@/platform-shortcuts";
import { copy } from "@/ui-copy";
import { botTriggers } from "@/ui-copy/bot-triggers";
import { botPlacement } from "@/bots/bot-window-scope";
import { windowScopeCopy } from "@/ui-copy/window-scope";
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

const BotTriggerSettings = lazy(() =>
  import("@/bots/triggers/BotTriggerSettings").then(
    ({ BotTriggerSettings }) => ({
      default: BotTriggerSettings,
    }),
  ),
);

const BotHome = lazy(() =>
  import("@/bots/home/BotHomePanel").then(({ BotHomePanel }) => ({
    default: BotHomePanel,
  })),
);
const BotTools = lazy(() =>
  import("@/bots/tools/BotToolsPanel").then(({ BotToolsPanel }) => ({
    default: BotToolsPanel,
  })),
);
const BotConnections = lazy(() =>
  import("@/bots/connections/BotConnectionsPanel").then(
    ({ BotConnectionsPanel }) => ({
      default: BotConnectionsPanel,
    }),
  ),
);

const text = copy.bots.activity;
const sections = [
  { id: "activity", label: text.tab, Icon: ActivityIcon },
  { id: "files", label: text.files, Icon: FolderSimpleIcon },
  { id: "tools", label: text.tools, Icon: ToolboxIcon },
  { id: "connections", label: text.connections, Icon: PlugsConnectedIcon },
] as const;
type Section = (typeof sections)[number]["id"];

export function BotTopBar({
  bot,
  channel,
  threadTitle,
  projectContext,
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
  projectContext?: string;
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
              <BotAvatar name={bot.name} seed={bot.id} color={bot.color} />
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
          <div className="ml-auto flex shrink-0 items-center gap-1">
            {bot && (
              <WindowClaimOwnerBadge claim={{ kind: "bot", id: bot.id }} />
            )}
            {bot && projectContext && (
              <span
                data-bot-project-context
                className="hidden max-w-36 truncate rounded-md bg-sidebar-accent px-2 py-1 text-meta text-muted-foreground min-[760px]:inline"
                title={text.projectContext(projectContext)}
              >
                {text.projectContext(projectContext)}
              </span>
            )}
            <Button
              ref={followRef}
              variant="ghost"
              size="icon-sm"
              onClick={onToggleInspector}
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
  const windows = useWindowStore((state) => state.windows);
  const windowLabel = useWindowStore((state) => state.label);
  if (bot && botPlacement(windows, windowLabel, bot.id) !== "workspace")
    return <BotElsewhere botId={bot.id} owner={ownerOfBot(windows, bot.id)} />;
  return <BotWorkspaceContent onToggleSidebar={onToggleSidebar} />;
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
      <BotAvatar name={bot.name} seed={bot.id} color={bot.color} size="lg" />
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
  const needs = decisions.length + mcp.waiting.length + workNeeds;

  const scope = useRef<HTMLDivElement>(null);
  const followRef = useRef<HTMLButtonElement>(null);
  const triggersOpener = useRef<HTMLButtonElement>(null);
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
    if (!botId || settingsFor) return;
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
  const [selection, setSelection] = useState<{
    bot: string;
    section: Section;
  } | null>(null);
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

  const section =
    bot && selection?.bot === bot.id ? selection.section : "activity";
  const currentSection =
    sections.find(({ id }) => id === section) ?? sections[0];

  function chooseSection(value: Section, reveal = false) {
    if (bot) setSelection({ bot: bot.id, section: value });
    if (reveal && !open) useBotInspector.getState().toggle();
  }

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

  const activity = (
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
  );
  const panel = (
    <>
      <div className="flex h-11 shrink-0 items-center justify-between gap-2 border-b border-sidebar-border px-3">
        <div className="flex min-w-0 items-center gap-2">
          <currentSection.Icon
            aria-hidden="true"
            className="size-4 shrink-0 text-muted-foreground"
          />
          <h2
            ref={geometry.docked ? undefined : drawerHeading}
            tabIndex={geometry.docked ? undefined : -1}
            className="truncate text-ui font-semibold outline-none"
          >
            {currentSection.label}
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
      {bot ? (
        <Tabs
          key={bot.id}
          value={section}
          activationMode="manual"
          onValueChange={(value) => {
            const next = sections.find(({ id }) => id === value);
            if (next) chooseSection(next.id);
          }}
          className="@container/bot-inspector min-h-0 flex-1 gap-0"
        >
          <TabsList
            aria-label={text.sections}

            className="w-full shrink-0 justify-between gap-0 px-2"
          >
            {sections.map(({ id, label, Icon }) => (
              <TabsTrigger key={id} value={id} className="gap-1 px-1 text-meta">
                <Icon
                  aria-hidden="true"
                  className="hidden size-3 @min-[342px]/bot-inspector:inline"
                />
                {label}
              </TabsTrigger>
            ))}
          </TabsList>
          <Suspense
            fallback={
              <p
                role="status"
                className="px-3 py-4 text-meta text-muted-foreground"
              >
                {text.loadingSection}
              </p>
            }
          >
            <TabsContent value="activity" className="min-h-0">
              {activity}
            </TabsContent>
            <TabsContent value="files" className="min-h-0 overflow-y-auto">
              <BotHome botId={bot.id} />
            </TabsContent>
            <TabsContent value="tools" className="min-h-0 overflow-y-auto">
              <BotTools key={bot.id} botId={bot.id} />
            </TabsContent>
            <TabsContent
              value="connections"
              className="min-h-0 overflow-y-auto"
            >
              <BotConnections
                botId={bot.id}
                onTriggers={(button) => {
                  triggersOpener.current = button;
                  setSettingsFor(subject);
                  setTriggersFor(subject);
                }}
              />
            </TabsContent>
          </Suspense>
        </Tabs>
      ) : (
        <div className="min-h-0 flex-1">
          <Suspense fallback={null}>{activity}</Suspense>
        </div>
      )}
    </>
  );

  return (
    <div ref={scope} data-bot-workspace className="flex min-h-0 min-w-0 flex-1">
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        <TopStripContent slot="page">
          <BotTopBar
            bot={bot}
            channel={channel}
            threadTitle={threadTitle}
            projectContext={projectContext}
            panelId={panelId}
            open={open}
            needs={needs}
            onToggleSidebar={onToggleSidebar}
            onToggleInspector={() => {
              if (section !== "activity") chooseSection("activity", true);
              else useBotInspector.getState().toggle();
            }}
            onSettings={() => setSettingsFor(subject)}
            followRef={followRef}
            menuRef={menuRef}
          />
        </TopStripContent>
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
      </div>
      {geometry.docked && available && (
        <BotInspectorDock
          id={panelId}
          label={bot ? text.sections : text.tab}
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
          <SheetTitle className="sr-only">
            {bot ? text.sections : text.tab}
          </SheetTitle>
          {panel}
        </SheetContent>
      </Sheet>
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
    </div>
  );
}
