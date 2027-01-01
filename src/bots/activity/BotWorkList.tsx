import { useId, useMemo, useState } from "react";
import { toast } from "sonner";
import {
  ArrowLeftIcon,
  ArrowSquareOutIcon,
  CaretRightIcon,
  CaretDownIcon,
} from "@phosphor-icons/react";

import {
  commands,
  type BotWorkItem,
  type BotWorkStatus,
  type BotSummary,
  type HarnessId,
} from "@/bindings";
import { groups, groupOf } from "@/bots/activity/activity-model";
import { BotAvatar } from "@/bots/BotAvatar";
import { isHostBot, selectedChannelOf, useBotsStore } from "@/bots/bots-store";
import { useChatStore } from "@/chat/chat-store";
import { WorkersBlock } from "@/chat/WorkersBlock";
import { LiveBotAvatar } from "@/bots/LiveBotAvatar";
import { workerSituation } from "@/bots/bot-face";
import { threadAge } from "@/bots/thread-age";
import { plainLine } from "@/chat/chat-transcript";
import { BotMarkdown } from "@/bots/BotMarkdown";
import { useHomeBotsStore } from "@/bots/home-bots-store";
import {
  bindTeamBotThread,
  originThread,
} from "@/bots/activity/team-bot-threads";
import { useBotWork } from "@/bots/activity/bot-work-store";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import {
  describeWorkLocation,
  workLocationIndex,
} from "@/bots/activity/work-location";
import { Button } from "@/components/ui/button";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { WIDE_LAYOUT_QUERY } from "@/hooks/layout-queries";
import { useMediaQuery } from "@/hooks/use-media-query";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { useNavigationStore } from "@/navigation/navigation-store";
import { useWorkAreaStore } from "@/work-area/work-area-store";
import { useTeamStore } from "@/team/team-store";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";
import { ownerOfWorktree } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";
import { showSession } from "@/workspace/projects/SessionList";
import { useWorkspaceStore } from "@/workspace/workspace-store";

const text = copy.bots.activity;
export function BotWorkList({
  bot,
  origin = null,
  worktree,
  compact = false,
  inspector,
}: {
  bot: BotSummary;
  origin?: string | null;
  worktree?: string;
  compact?: boolean;
  inspector?: "bot" | "channel";
}) {
  const source = useBotWork(bot.id, origin);
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const locations = useMemo(
    () => workLocationIndex(repos, worktrees),
    [repos, worktrees],
  );
  // A host's folders are no checkout of this window: its folder and machine say where.
  const located = (path: string) =>
    isHostBot(bot.id)
      ? `${path.split("/").pop()} · ${bot.team ?? ""}`
      : describeWorkLocation(locations.get(path));
  const rows = worktree
    ? source.rows.filter((item) => item.teamWorktree === worktree)
    : source.rows;
  const [selected, setSelected] = useState<string | null>(null);
  const [showClosed, setShowClosed] = useState(false);
  const item = rows.find((row) => row.id === selected);
  const id = useId();
  const needs = rows.filter((row) => row.status === "needsYou").length;

  return (
    <section className="space-y-2.5 px-3 py-3" aria-labelledby={id}>
      {item ? (
        <BotWorkDetail
          key={item.id}
          id={id}
          item={item}
          bot={bot.id}
          origin={origin}
          unavailable={source.unavailable}
          executionLocation={located(item.executionWorktree)}
          teamLocation={
            item.executionWorktree === item.teamWorktree
              ? null
              : located(item.teamWorktree)
          }
          onBack={() => setSelected(null)}
        />
      ) : (
        <>
          <header
            className={
              inspector === "bot"
                ? "sr-only"
                : "flex min-w-0 items-center gap-2"
            }
          >
            {!compact && (
              <LiveBotAvatar name={bot.name} seed={bot.id} color={bot.color} />
            )}
            <div className="min-w-0">
              <h2 id={id} className="truncate text-ui font-semibold">
                {compact ? text.tab : bot.name}
              </h2>
              {needs > 0 && (
                <p className="text-meta text-muted-foreground">
                  {text.needsCount(needs)}
                </p>
              )}
            </div>
          </header>
          {source.unavailable && (
            <p role="status" className="text-meta text-muted-foreground">
              {text.unavailable}
            </p>
          )}
          {!source.unavailable && rows.length === 0 && (
            <p className="text-meta text-muted-foreground">
              {source.loading ? text.loading : text.empty}
            </p>
          )}
          {groups.map((group) => {
            const members = rows.filter((row) => groupOf(row.status) === group);
            if (!members.length) return null;
            const list = (
              <ul className="space-y-0.5">
                {members.map((row) => (
                  <li key={row.id}>
                    <WorkRow
                      item={row}
                      location={located(row.executionWorktree)}
                      onOpen={() => setSelected(row.id)}
                    />
                  </li>
                ))}
              </ul>
            );
            return inspector && group === "closed" ? (
              <details
                key={group}
                data-activity-group={group}
                className="group/closed"
                open={showClosed}
                onToggle={(event) => setShowClosed(event.currentTarget.open)}
              >
                <summary className="flex cursor-pointer list-none items-center gap-1 rounded-md px-1 py-1 text-meta text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring [&::-webkit-details-marker]:hidden">
                  <CaretDownIcon
                    aria-hidden="true"
                    className="size-3 -rotate-90 group-open/closed:rotate-0"
                  />
                  {text.closedCount(members.length)}
                </summary>
                {list}
              </details>
            ) : (
              <section key={group} data-activity-group={group}>
                <h3 className="mb-1 px-1 text-meta text-muted-foreground">
                  {inspector && group === "needs"
                    ? text.workerNeeds
                    : text.group[group]}
                </h3>
                {list}
              </section>
            );
          })}
        </>
      )}
    </section>
  );
}

const FACES = ["rose", "sky", "indigo", "violet", "amber", "green", "teal"];

/** A worker's own face, with the agent that runs it in the corner. */
function WorkerFace({ item }: { item: BotWorkItem }) {
  // The same worker keeps its face.
  const color =
    FACES[
      [...item.memberId].reduce((sum, c) => sum + c.charCodeAt(0), 0) %
        FACES.length
    ]!;
  const agent = item.agent as HarnessId | null;
  return (
    <span className="relative mr-2 grid size-14 shrink-0 place-items-center">
      <BotAvatar
        name={item.role || item.task}
        seed={item.memberId}
        color={color}
        size="xl"
        situation={workerSituation(item.status)}
      />
      {agent && (
        <span
          data-worker-agent={agent}
          title={item.model ?? agent}
          className="absolute right-0 bottom-0 grid size-5 place-items-center rounded-full bg-card shadow-sm"
        >
          <AgentBrandIcon harness={agent} aria-hidden className="size-3" />
          <span className="sr-only">{item.model ?? agent}</span>
        </span>
      )}
    </span>
  );
}

/** A worker of the bot: its own face and what it last said. */
function WorkRow({
  item,
  location,
  onOpen,
}: {
  item: BotWorkItem;
  location: string;
  onOpen: () => void;
}) {
  const [now] = useState(() => Math.floor(Date.now() / 1000));
  const last = item.reports.at(-1);
  const name = item.role || item.task;
  return (
    <button
      type="button"
      data-work-item={item.id}
      onClick={onOpen}
      className="group flex w-full min-w-0 items-center gap-3 rounded-lg px-2 py-2 text-left transition-colors outline-none hover:bg-muted/50 focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none"
    >
      <WorkerFace item={item} />
      <span className="min-w-0 flex-1">
        <span className="flex items-baseline gap-2">
          <span className="min-w-0 flex-1 truncate text-ui font-medium">
            {name}
          </span>
          {last && (
            <span className="shrink-0 text-meta text-muted-foreground">
              {threadAge(last.createdAt, now)}
            </span>
          )}
        </span>
        <span className="line-clamp-2 text-nested text-muted-foreground group-hover:text-foreground">
          {plainLine(last?.body ?? item.task)}
        </span>
        <span className="mt-0.5 block truncate text-meta text-muted-foreground">
          <span className="sr-only">{text.workerStatus[item.status]} · </span>
          {item.status !== "done" && (
            <span aria-hidden>{text.workerStatus[item.status]} · </span>
          )}
          {location}
        </span>
      </span>
    </button>
  );
}

function StatusDot({ status }: { status: BotWorkStatus }) {
  const tone =
    status === "failed"
      ? "bg-destructive"
      : status === "done" || status === "working"
        ? "bg-live"
        : status === "needsYou"
          ? "bg-warning"
          : "border border-muted-foreground";
  return (
    <span
      aria-hidden="true"
      className={`size-2 shrink-0 rounded-full ${tone}`}
    />
  );
}

/** A host's worker opens over the conversation on screen, there being no checkout here. */
function openHostWorker(bot: string, item: BotWorkItem) {
  if (!item.sessionId) return;
  const channel = selectedChannelOf(useBotsStore.getState());
  useChatStore
    .getState()
    .openWorker(
      channel ? `channel:${channel.id}` : `bot:${bot}:`,
      item.sessionId,
    );
  // Narrow, the area lies over the conversation.
  const width = document.querySelector("[data-workspace-frame]")?.clientWidth;
  if (width !== undefined && width <= 936)
    useWorkAreaStore.getState().setOpen(false);
}

function BotWorkDetail({
  id,
  item,
  bot,
  origin,
  unavailable,
  executionLocation,
  teamLocation,
  onBack,
}: {
  id: string;
  item: BotWorkItem;
  bot: string;
  origin: string | null;
  unavailable: boolean;
  executionLocation: string;
  teamLocation: string | null;
  onBack: () => void;
}) {
  const wide = useMediaQuery(WIDE_LAYOUT_QUERY);
  const [opening, setOpening] = useState(false);
  const open = async (changes: boolean) => {
    setOpening(true);
    try {
      const current = (await unwrap(commands.botsWork(bot, origin))).find(
        (row) => row.id === item.id,
      );
      if (
        !current ||
        current.status === "disconnected" ||
        current.status === "unknown"
      )
        throw new Error(text.unavailable);
      // A host's worker folder becomes a checkout of this window to show what changed in it.
      if (
        changes &&
        isHostBot(bot) &&
        current.sessionId?.includes("@") !== false
      ) {
        const key = await unwrap(
          commands.botsHostWorktree(bot, current.executionWorktree),
        );
        const store = useWorkspaceStore.getState();
        await store.load();
        useHomeBotsStore.getState().leave();
        useNavigationStore.getState().showProjects(wide);
        if (!wide) useNavigationStore.getState().setDrawerOpen(false);
        store.selectWorktree(key);
        useWorkAreaStore.getState().show(key, "changes");
        return;
      }
      // Navigation is read-only and follows an exact, current assignment, not a terminal title.
      const targetPath = changes
        ? current.executionWorktree
        : current.teamWorktree;
      const windowState = useWindowStore.getState();
      const workspaceState = useWorkspaceStore.getState();
      const owner = ownerOfWorktree(
        windowState.windows,
        {
          repos: workspaceState.repos,
          folders: workspaceState.folders,
          worktrees: workspaceState.worktrees,
        },
        targetPath,
      );
      if (owner !== windowState.label) {
        await windowState.focus(owner);
        return;
      }
      useHomeBotsStore.getState().leave();
      useNavigationStore.getState().showProjects(wide);
      if (!wide) useNavigationStore.getState().setDrawerOpen(false);
      // A worker of the chat is a conversation of its own.
      if (!changes && current.sessionId?.startsWith("worker-")) {
        showSession({
          kind: "worker",
          id: current.sessionId,
          worktree: current.executionWorktree,
        });
        return;
      }
      workspaceState.selectWorktree(targetPath);
      if (changes) {
        useWorkAreaStore.getState().show(targetPath, "changes");
      } else {
        await useTeamStore.getState().load();
        const team = useTeamStore.getState();
        const assigned = team.members.find(
          (member) =>
            member.id === current.memberId &&
            member.worktree === current.teamWorktree,
        );
        const parent = team.members.find(
          (member) => member.id === assigned?.parentId,
        );
        const thread = originThread(current.origin, bot);
        if (thread && parent?.kind === "bot" && parent.botId === bot) {
          bindTeamBotThread(parent.id, thread);
        }
        if (current.sessionId)
          useTerminalStore.getState().setActive(targetPath, current.sessionId);
      }
    } catch (error) {
      toast.error(text.openFailed, { description: errorMessage(error) });
    } finally {
      setOpening(false);
    }
  };
  const blocked =
    opening ||
    unavailable ||
    item.status === "disconnected" ||
    item.status === "unknown";
  return (
    <>
      <div className="flex items-center gap-2">
        <TooltipIconButton label={copy.rightPanel.back} onClick={onBack}>
          <ArrowLeftIcon />
        </TooltipIconButton>
        <WorkerFace item={item} />
        <div className="min-w-0">
          <h2 id={id} className="truncate text-ui leading-7 font-medium">
            {item.role || item.task}
          </h2>
          <p className="flex flex-wrap items-center gap-x-1.5 text-meta text-muted-foreground">
            <StatusDot status={item.status} />
            <span>{text.workerStatus[item.status]}</span>
            <span>· {executionLocation}</span>
            {teamLocation && (
              <span>
                · {copy.bots.projectContext.team}: {teamLocation}
              </span>
            )}
          </p>
        </div>
      </div>
      {unavailable && (
        <p className="text-meta text-muted-foreground">{text.unavailable}</p>
      )}
      {item.reports.length > 0 && (
        <section aria-label={text.reports}>
          <h3 className="mb-1 text-ui text-muted-foreground">{text.reports}</h3>
          <ol className="space-y-3">
            {item.reports.map((report) => (
              <li
                key={report.id}
                className="min-w-0 space-y-2 text-ui break-words"
              >
                <BotMarkdown>{report.body}</BotMarkdown>
              </li>
            ))}
          </ol>
        </section>
      )}
      {(item.task || item.acceptance) && (
        <details className="group/task">
          <summary className="flex h-7 cursor-pointer list-none items-center gap-1 rounded-md text-ui text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring [&::-webkit-details-marker]:hidden">
            <CaretRightIcon
              aria-hidden
              className="size-3 transition-transform group-open/task:rotate-90 motion-reduce:transition-none"
            />
            {text.task}
          </summary>
          <div className="space-y-2 pl-4 text-nested break-words whitespace-pre-wrap text-muted-foreground">
            {item.task && <p>{item.task}</p>}
            {item.acceptance && (
              <p>
                <span className="text-foreground">{text.doneWhen}: </span>
                {item.acceptance}
              </p>
            )}
          </div>
        </details>
      )}
      {/* A host's worker has no checkout here: its card and its conversation show it. */}
      {isHostBot(bot) && item.sessionId && (
        <WorkersBlock sessions={[item.sessionId]} plain />
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          variant="secondary"
          size="sm"
          disabled={blocked}
          onClick={() =>
            isHostBot(bot) ? openHostWorker(bot, item) : void open(false)
          }
        >
          <ArrowSquareOutIcon aria-hidden="true" />
          {text.openWorker}
        </Button>
        {item.reports.some((report) => report.hasChanges) && (
          <Button
            variant="secondary"
            size="sm"
            disabled={blocked}
            onClick={() => void open(true)}
          >
            {text.changes}
          </Button>
        )}
      </div>
    </>
  );
}
