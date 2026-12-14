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
} from "@/bindings";
import { groups, groupOf } from "@/bots/activity/activity-model";
import { BotAvatar } from "@/bots/BotAvatar";
import {
  bindTeamBotThread,
  originThread,
} from "@/bots/activity/team-bot-threads";
import { useBotWork } from "@/bots/activity/bot-work-store";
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
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";
import { ownerOfWorktree } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";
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
          executionLocation={describeWorkLocation(
            locations.get(item.executionWorktree),
          )}
          teamLocation={
            item.executionWorktree === item.teamWorktree
              ? null
              : describeWorkLocation(locations.get(item.teamWorktree))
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
              <BotAvatar name={bot.name} seed={bot.id} color={bot.color} />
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
                    <button
                      type="button"
                      data-work-item={row.id}
                      onClick={() => setSelected(row.id)}
                      className="flex w-full min-w-0 items-center gap-2 rounded-md px-1.5 py-1.5 text-left hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring"
                    >
                      <StatusDot status={row.status} />
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-nested font-medium">
                          {row.task || row.role}
                        </span>
                        <span className="block truncate text-meta text-muted-foreground">
                          {text.workerStatus[row.status]} ·{" "}
                          {describeWorkLocation(
                            locations.get(row.executionWorktree),
                          )}
                        </span>
                      </span>
                      <CaretRightIcon
                        aria-hidden="true"
                        className="size-3 shrink-0 text-muted-foreground"
                      />
                    </button>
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
      useNavigationStore.getState().selectView("projects", wide);
      if (!wide) useNavigationStore.getState().setDrawerOpen(false);
      workspaceState.selectWorktree(targetPath);
      if (changes) {
        useRightPanelStore.getState().show("changes", wide);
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
        if (
          current.sessionId &&
          (await useTeamStore.getState().revealMember(current.memberId))
        ) {
          useTeamStore.getState().select(current.memberId);
          useRightPanelStore.getState().openDocked();
        }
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
      <div className="flex items-center gap-1.5">
        <TooltipIconButton label={copy.rightPanel.back} onClick={onBack}>
          <ArrowLeftIcon />
        </TooltipIconButton>
        <h2 id={id} className="min-w-0 text-ui font-semibold break-words">
          {item.task || item.role}
        </h2>
      </div>
      <div className="flex items-center gap-2 text-meta text-muted-foreground">
        <StatusDot status={item.status} />
        <span>
          {text.workerStatus[item.status]} · {item.role}
        </span>
      </div>
      <dl className="grid gap-1 text-meta text-muted-foreground">
        <div>
          <dt className="font-medium text-foreground">
            {copy.bots.projectContext.execution}
          </dt>
          <dd className="break-words">{executionLocation}</dd>
        </div>
        {teamLocation && (
          <div>
            <dt className="font-medium text-foreground">
              {copy.bots.projectContext.team}
            </dt>
            <dd className="break-words">{teamLocation}</dd>
          </div>
        )}
      </dl>
      {unavailable && (
        <p className="text-meta text-muted-foreground">{text.unavailable}</p>
      )}
      {item.acceptance && (
        <div className="rounded-md border border-border px-2 py-1.5">
          <h3 className="text-meta font-medium">{text.doneWhen}</h3>
          <p className="break-words whitespace-pre-wrap text-nested text-muted-foreground">
            {item.acceptance}
          </p>
        </div>
      )}
      <div className="flex flex-wrap gap-1.5">
        <Button
          variant="outline"
          size="sm"
          disabled={blocked}
          onClick={() => void open(false)}
        >
          <ArrowSquareOutIcon aria-hidden="true" />
          {text.openTeam}
        </Button>
        {item.reports.some((report) => report.hasChanges) && (
          <Button
            variant="outline"
            size="sm"
            disabled={blocked}
            onClick={() => void open(true)}
          >
            {text.changes}
          </Button>
        )}
      </div>
      {item.reports.length > 0 && (
        <section aria-label={text.reports}>
          <h3 className="mb-1 text-meta text-muted-foreground">
            {text.reports}
          </h3>
          <ol className="space-y-2 border-l border-border pl-3">
            {item.reports.map((report) => (
              <li
                key={report.id}
                className="text-nested break-words whitespace-pre-wrap"
              >
                {report.body}
              </li>
            ))}
          </ol>
        </section>
      )}
    </>
  );
}
