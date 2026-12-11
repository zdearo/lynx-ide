import { EyeIcon, GitBranchIcon } from "@phosphor-icons/react";
import { useId, type ReactNode } from "react";

import { relativeTime } from "@/changes/commits/commit-time";
import { useChangesStore } from "@/changes/changes-store";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { CaretRightIcon, XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { useNow } from "@/hooks/use-now";
import { useRefreshWhileVisible } from "@/lib/use-refresh-while-visible";
import {
  usePullRequestStore,
  type PullRequestView,
} from "@/pull-request/pull-request-store";
import { badgeOf } from "@/pull-request/pull-request-view";
import {
  useRightPanelStore,
  type WorkspaceSection,
} from "@/right-panel/right-panel-store";
import {
  RIGHT_PANEL_TABS,
  type RightPanelTab,
} from "@/right-panel/right-panel-tabs";
import {
  latestActivityOf,
  lineTotalsOf,
  queriesOfMember,
} from "@/right-panel/workspace-overview";
import type { TeamActionKind, TeamStatus } from "@/team/team-fixtures";
import { TeamMemberPanel } from "@/team/TeamMemberPanel";
import { TeamQueryList } from "@/team/TeamQueryList";
import { TeamStatusIcon } from "@/team/TeamStatus";
import { useTeamMembersOf, useTeamStore } from "@/team/team-store";
import { useTeamQueries } from "@/team/use-team-queries";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";
import { useSelectedWorktree } from "@/workspace/worktrees/use-selected-worktree";
import { worktreeLabel } from "@/workspace/worktrees/worktree-label";

/** GitHub's own numbers move slowly; the pull request row reads them as often as its tab does. */
const PULL_REQUEST_POLL_MS = 60_000;

/**
 * The side panel with no section open: the sheet of the picked member, or the
 * worktree's overview. The rows show the changes and the pull request even when their tabs are closed, so the overview
 * reads them itself.
 */
export function WorkspaceOverview() {
  const selected = useSelectedWorktree();
  const path = selected?.worktree.path ?? null;
  const members = useTeamMembersOf(path);
  const detailsId = useTeamStore((state) => state.detailsId);
  const liveSessions = useTerminalStore((state) => state.sessions);
  const noteCount = useTeamStore((state) =>
    path ? state.notes.filter((note) => note.worktree === path).length : 0,
  );
  const queries = useTeamQueries(path);
  const files = useChangesStore((state) =>
    path ? state.byWorktree[path]?.files : undefined,
  );
  const pullRequest = usePullRequestStore((state) =>
    path ? state.byWorktree[path] : undefined,
  );
  const now = useNow();
  useRefreshWhileVisible(
    path,
    (target) => void usePullRequestStore.getState().refresh(target),
    PULL_REQUEST_POLL_MS,
  );

  const roleOf = (memberId: string) =>
    members.find((member) => member.id === memberId)?.role ?? memberId;

  const picked = members.find((member) => member.id === detailsId);
  if (picked) {
    return (
      <TeamMemberPanel
        member={picked}
        queries={queriesOfMember(queries, picked.id)}
        roleOf={roleOf}
      />
    );
  }

  const totals = files ? lineTotalsOf(files) : null;
  const changesSummary =
    totals && (totals.added > 0 || totals.removed > 0) ? (
      <>
        <span className="font-mono text-diff-added">+{totals.added}</span>
        <span className="font-mono text-diff-removed">−{totals.removed}</span>
      </>
    ) : null;
  const agents = members.filter((member) => member.kind === "agent");
  const needsYou = agents.filter(
    (member) => member.status === "needsYou",
  ).length;
  const latest = latestActivityOf(members);

  return (
    <>
      <header className="flex shrink-0 items-center gap-2 px-3 py-2.5">
        <GitBranchIcon
          aria-hidden
          className="size-4 shrink-0 text-muted-foreground"
        />
        <h2 className="min-w-0 flex-1 truncate text-ui font-semibold">
          {selected
            ? worktreeLabel(selected.worktree).text
            : copy.rightPanel.label}
        </h2>
        <TooltipIconButton
          label={copy.rightPanel.close}
          onClick={() => useRightPanelStore.getState().toggle(true)}
        >
          <XIcon />
        </TooltipIconButton>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <ul className="grid grid-cols-1 gap-0.5 border-t border-hairline px-2.5 py-2">
          {RIGHT_PANEL_TABS.filter((tab) => tab.id !== "notes" || path).map(
            (tab) => (
              <OverviewRow
                key={tab.id}
                tab={tab}
                summary={
                  tab.id === "changes"
                    ? changesSummary
                    : tab.id === "pull-request"
                      ? pullRequestSummaryOf(pullRequest)
                      : tab.id === "notes" && noteCount > 0
                        ? copy.team.note.count(noteCount)
                        : null
                }
              />
            ),
          )}
        </ul>
        {agents.length > 0 && (
          <section
            aria-label={copy.rightPanel.agents}
            className="border-t border-hairline px-2.5 py-2.5"
          >
            <div className="flex items-center justify-between gap-2 px-1.5">
              <h3 className="text-nested font-semibold">
                {copy.rightPanel.agents}
              </h3>
              {needsYou > 0 && (
                <span className="text-meta text-attention">
                  {copy.team.summary.needsYou(needsYou)}
                </span>
              )}
            </div>
            <ul className="mt-1 grid grid-cols-1 gap-0.5">
              {agents.map((member) => (
                <li key={member.id} className="flex items-center gap-0.5">
                  <button
                    type="button"
                    aria-label={copy.team.rowLabel(
                      member.role,
                      copy.team.status[member.status],
                    )}
                    onClick={() => useTeamStore.getState().select(member.id)}
                    className="flex h-8 min-w-0 flex-1 items-center gap-2 rounded-md px-1.5 text-left text-nested hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
                  >
                    <AgentBrandIcon
                      harness={member.harness}
                      aria-hidden
                      className="size-3.5 shrink-0"
                    />
                    <span className="min-w-0 flex-1 truncate">
                      {member.role}
                    </span>
                    <span className="flex shrink-0 items-center gap-1.5 text-meta text-muted-foreground">
                      <TeamStatusIcon status={member.status} />
                      {copy.team.status[member.status]}
                    </span>
                  </button>
                  <TooltipIconButton
                    label={copy.team.focusTerminalOf(member.role)}
                    className="shrink-0 text-muted-foreground"
                    // Only a live session has a terminal to focus.
                    disabled={
                      !liveSessions.some(
                        (session) => session.id === member.sessionId,
                      )
                    }
                    onClick={() => void focusFromList(member.id)}
                  >
                    <EyeIcon />
                  </TooltipIconButton>
                </li>
              ))}
            </ul>
          </section>
        )}
        <TeamQueryList views={queries} roleOf={roleOf} />
        {latest && (
          <section
            aria-label={copy.rightPanel.latestActivity}
            className="border-t border-hairline px-2.5 py-2.5"
          >
            <h3 className="px-1.5 text-nested font-semibold">
              {copy.rightPanel.latestActivity}
            </h3>
            <div className="mt-1 flex min-w-0 items-center gap-2 px-1.5 text-nested">
              <TeamStatusIcon status={statusOfActivity(latest.activity.kind)} />
              <span className="min-w-0 flex-1 truncate">
                {copy.rightPanel.activityOf(
                  latest.member.role,
                  latest.activity.text,
                )}
              </span>
              <span className="shrink-0 text-meta text-muted-foreground">
                {relativeTime(latest.activity.at, now)}
              </span>
            </div>
          </section>
        )}
      </div>
    </>
  );
}

/** A way into one of the side panel's tabs, with what that tab says at a glance. */
function OverviewRow({
  tab,
  summary,
}: {
  tab: RightPanelTab<WorkspaceSection>;
  summary: ReactNode;
}) {
  const summaryId = useId();
  return (
    <li>
      <button
        type="button"
        aria-label={tab.label}
        aria-describedby={summary ? summaryId : undefined}
        onClick={() => useRightPanelStore.getState().selectSection(tab.id)}
        className="flex h-8 w-full items-center gap-2 rounded-md px-1.5 text-left text-ui hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
      >
        <tab.icon
          aria-hidden
          className="size-4 shrink-0 text-muted-foreground"
        />
        <span className="min-w-0 flex-1 truncate">{tab.label}</span>
        {summary ? (
          <span
            id={summaryId}
            className="flex shrink-0 items-center gap-1.5 text-meta text-muted-foreground tabular-nums"
          >
            {summary}
          </span>
        ) : (
          <CaretRightIcon
            aria-hidden
            className="size-3.5 shrink-0 text-muted-foreground"
          />
        )}
      </button>
    </li>
  );
}

/** The pull request row's words: its number and state, or that the branch has none. Nothing while it is read. */
function pullRequestSummaryOf(
  view: PullRequestView | undefined,
): string | null {
  if (view?.status !== "ready") return null;
  const { pullRequest } = view;
  if (!pullRequest) return copy.rightPanel.noPullRequest;
  return `#${pullRequest.number} · ${copy.pullRequest.badge[badgeOf(pullRequest)]}`;
}

/** The icon of an activity: how the message that said it ended. */
function statusOfActivity(kind: TeamActionKind | undefined): TeamStatus {
  if (kind === "done" || kind === "failed" || kind === "needsYou") return kind;
  return "idle";
}

/** Shows a member's terminal in focus from the list: its branch is opened first, so the map can draw it. */
async function focusFromList(id: string) {
  const store = useTeamStore.getState();
  if (await store.revealMember(id)) store.focusTerminal(id);
}
