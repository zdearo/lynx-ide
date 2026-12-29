import { useId, useRef, useState } from "react";
import { toast } from "sonner";

import { brokenChecksPrompt } from "@/agents/fix-prompts";
import { fixWithAgent, useHasFixAgent } from "@/agents/fix-with-agent";
import { commands, type PullRequest } from "@/bindings";
import {
  ArrowLeftIcon,
  ArrowsClockwiseIcon,
  GitPullRequestIcon,
  SparkleIcon,
} from "@phosphor-icons/react";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { useDialogStore } from "@/dialog-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { useRefreshWhileVisible } from "@/lib/use-refresh-while-visible";
import { cn } from "@/lib/utils";
import { FilterStrip } from "@/components/SegmentedControl";
import { PullRequestFiles } from "@/pull-request/PullRequestFiles";
import { CreatePullRequestForm } from "@/pull-request/CreatePullRequestForm";
import { CheckRow } from "@/pull-request/CheckRow";
import { PullRequestActions } from "@/pull-request/PullRequestActions";
import { PullRequestDiscussion } from "@/pull-request/PullRequestDiscussion";
import { usePullRequestDiscussionStore } from "@/pull-request/pull-request-discussion-store";
import {
  usePullRequestStore,
  type PullRequestView,
} from "@/pull-request/pull-request-store";
import {
  badgeOf,
  countChecks,
  sortChecks,
  type PullRequestBadge,
} from "@/pull-request/pull-request-view";
import { ExpandSectionButton } from "@/right-panel/ExpandSectionButton";
import { copy } from "@/ui-copy";
import { useSelectedWorktree } from "@/workspace/worktrees/use-selected-worktree";
import { worktreeLabel } from "@/workspace/worktrees/worktree-label";

/** GitHub's own numbers move slowly; a minute is fresh enough without hammering the API. */
const POLL_MS = 60_000;

const BADGE_TEXT: Record<PullRequestBadge, string> = {
  draft: copy.pullRequest.badge.draft,
  open: copy.pullRequest.badge.open,
  merged: copy.pullRequest.badge.merged,
  closed: copy.pullRequest.badge.closed,
};

const BADGE_DOT: Record<PullRequestBadge, string> = {
  draft: "bg-muted-foreground",
  open: "bg-diff-added",
  merged: "bg-diff-added",
  closed: "bg-diff-removed",
};

/** What a failed read says, by the kind the backend named. */
function errorText(
  view: Extract<PullRequestView, { status: "error" }>,
): string {
  switch (view.kind) {
    case "ghNotInstalled":
      return copy.pullRequest.error.notInstalled;
    case "ghNotLoggedIn":
      return copy.pullRequest.error.notLoggedIn;
    case "ghNoRemote":
      return copy.pullRequest.error.noRemote;
    case "pullRequest":
      return view.message;
    default:
      return copy.pullRequest.error.internal;
  }
}

/** The state as a chip: the dot and the word, so the colour is never the only signal. */
function StateChip({ badge }: { badge: PullRequestBadge }) {
  return (
    <span className="inline-flex shrink-0 items-center gap-1.5 rounded-sm border border-hairline px-1.5 py-0.5 text-meta font-medium">
      <span
        aria-hidden
        className={cn("size-1.5 rounded-full", BADGE_DOT[badge])}
      />
      {BADGE_TEXT[badge]}
    </span>
  );
}

function BranchPill({ name }: { name: string }) {
  return (
    <span className="min-w-0 truncate rounded-sm border border-hairline px-1.5 py-px font-mono text-foreground">
      {name}
    </span>
  );
}

/** The pull request of the selected worktree's branch, with its checks. */
export function PullRequestPanel({
  embedded = false,
  full = false,
}: {
  embedded?: boolean;
  full?: boolean;
}) {
  const selected = useSelectedWorktree();
  const worktreePath = selected?.worktree.path ?? null;
  const view = usePullRequestStore((state) =>
    worktreePath ? state.byWorktree[worktreePath] : undefined,
  );
  useRefreshWhileVisible(
    worktreePath,
    (path) => void usePullRequestStore.getState().refresh(path),
    POLL_MS,
  );

  if (!selected || !worktreePath) {
    return (
      <p className="px-3 py-3 text-ui text-muted-foreground">
        {copy.pullRequest.noWorktree}
      </p>
    );
  }

  const path = worktreePath;
  const refresh = () => void usePullRequestStore.getState().refresh(path);

  return (
    <div className="relative flex h-full flex-col">
      {!embedded && (
        <div className="flex h-8 shrink-0 items-center justify-between pr-1.5 pl-3">
          <h2 className="min-w-0 truncate text-xs font-medium text-muted-foreground">
            {copy.pullRequest.title}
            <span className="font-normal">
              {" "}
              · {worktreeLabel(selected.worktree).text}
            </span>
          </h2>
          <TooltipIconButton label={copy.pullRequest.refresh} onClick={refresh}>
            <ArrowsClockwiseIcon />
          </TooltipIconButton>
        </div>
      )}

      {embedded && !full && !(view?.status === "ready" && view.pullRequest) && (
        <div className="absolute top-2 right-2 z-10">
          <ExpandSectionButton section="pull-request" />
        </div>
      )}

      {!view || view.status === "loading" ? (
        <p className="px-3 py-3 text-ui text-muted-foreground" aria-busy="true">
          {copy.pullRequest.loading}
        </p>
      ) : view.status === "error" ? (
        <div className="space-y-2.5 px-3 py-3" role="alert">
          <div className="space-y-1">
            <p className="text-ui text-destructive">
              {copy.pullRequest.error.title}
            </p>
            <p className="text-meta break-words text-muted-foreground">
              {errorText(view)}
            </p>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button variant="outline" size="sm" onClick={refresh}>
              {copy.pullRequest.retry}
            </Button>
            {view.kind === "ghNoRemote" && (
              <Button
                size="sm"
                onClick={() => useDialogStore.getState().askCreateRemote(path)}
              >
                {copy.pullRequest.createRemote.button}
              </Button>
            )}
          </div>
        </div>
      ) : view.pullRequest === null ? (
        <ScrollArea className="min-h-0 flex-1">
          <CreatePullRequestForm worktreePath={path} />
        </ScrollArea>
      ) : (
        <ScrollArea className="min-h-0 flex-1">
          <PullRequestDetails
            key={JSON.stringify([path, view.pullRequest.number])}
            compact={embedded && !full}
            worktreePath={path}
            pullRequest={view.pullRequest}
            onCleanUp={
              // The main worktree is the repository itself: there is nothing to clean up.
              view.pullRequest.state === "merged" && !selected.worktree.isMain
                ? () =>
                    useDialogStore.getState().askCleanUp({
                      repoId: selected.repo.id,
                      worktree: selected.worktree,
                    })
                : undefined
            }
          />
        </ScrollArea>
      )}
    </div>
  );
}

function PullRequestDetails({
  worktreePath,
  pullRequest,
  onCleanUp,
  compact,
}: {
  /** The side panel: a summary, with the merge and the clean up. */
  compact: boolean;
  worktreePath: string;
  pullRequest: PullRequest;
  /** Present when the pull request is merged and this worktree can be removed. */
  onCleanUp?: () => void;
}) {
  const badge = badgeOf(pullRequest);
  const counts = countChecks(pullRequest.checks);
  const mergeStatusId = useId();
  const detailsContent = useRef<HTMLDivElement>(null);
  const canUseAgent = useHasFixAgent();
  const hasFixAgent = canUseAgent;
  const [subview, setSubview] = useState<"checks" | "discussion" | "files">(
    "discussion",
  );
  function showDetails(view: "checks" | "discussion") {
    setSubview(view);
    // The selected section is mounted by the next render, including from Files.
    requestAnimationFrame(() => detailsContent.current?.focus());
  }

  const discussion = usePullRequestDiscussionStore(
    (state) => state.byWorktree[worktreePath],
  );
  const discussionCount =
    discussion?.status === "ready"
      ? discussion.discussion.comments.length +
        discussion.discussion.reviews.length +
        discussion.discussion.threads.length
      : 0;
  // The conversation moves on GitHub too: read it again every minute while the tab is open.
  useRefreshWhileVisible(
    compact ? null : worktreePath,
    (path) =>
      void usePullRequestDiscussionStore
        .getState()
        .refresh(path, pullRequest.number),
    POLL_MS,
  );
  const review = pullRequest.review;
  const reviewText =
    review === "approved"
      ? copy.pullRequest.review.approved
      : review === "changesRequested"
        ? copy.pullRequest.review.changesRequested
        : review === "reviewRequired"
          ? copy.pullRequest.review.reviewRequired
          : copy.pullRequest.review.none;
  const reviewClass =
    review === "approved"
      ? "text-diff-added"
      : review === "changesRequested"
        ? "text-diff-removed"
        : "text-muted-foreground";
  const checksText =
    pullRequest.checks.length === 0
      ? copy.pullRequest.checks.short
      : copy.pullRequest.checks.summary(
          counts.passed,
          counts.failed,
          counts.pending,
        );
  const checksClass =
    counts.failed > 0
      ? "text-diff-removed"
      : pullRequest.checks.length > 0 && counts.pending === 0
        ? "text-diff-added"
        : "text-muted-foreground";

  async function openOnGitHub() {
    try {
      await unwrap(commands.openLink(pullRequest.url));
    } catch (error) {
      toast.error(copy.pullRequest.openFailed, {
        description: errorMessage(error),
      });
    }
  }

  const branches = (
    <>
      <BranchPill name={pullRequest.baseBranch} />
      <ArrowLeftIcon
        aria-hidden
        weight="regular"
        className="size-3 shrink-0 text-muted-foreground"
      />
      <BranchPill name={pullRequest.headBranch} />
    </>
  );

  const reviewNeedsAttention =
    review === "reviewRequired" || review === "changesRequested";
  const statusSummary = (
    <section
      aria-label={copy.pullRequest.actions.statusLabel}
      className={cn(
        "min-w-0 space-y-2 border-t border-hairline pt-2.5",
        !compact && "rounded-lg border bg-card px-3 py-2.5",
      )}
    >
      {pullRequest.state === "open" && !pullRequest.isDraft && (
        <p
          id={mergeStatusId}
          className={cn(
            "text-meta break-words",
            pullRequest.mergeState === "blocked" ||
              pullRequest.mergeState === "conflicting"
              ? "text-diff-removed"
              : "text-muted-foreground",
          )}
        >
          {copy.pullRequest.actions.mergeState[pullRequest.mergeState](
            pullRequest.baseBranch,
          )}
        </p>
      )}
      <dl
        className={cn(
          "grid min-w-0 gap-1.5 text-ui",
          !compact && "sm:grid-cols-2 sm:gap-4",
        )}
      >
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-x-2 gap-y-0.5">
          <dt className="text-muted-foreground">
            {copy.pullRequest.review.title}
          </dt>
          <dd className={cn("text-right", reviewClass)}>{reviewText}</dd>
        </div>
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-x-2 gap-y-0.5">
          <dt className="text-muted-foreground">
            {copy.pullRequest.discussion.checksTab}
          </dt>
          <dd className={cn("text-right tabular-nums", checksClass)}>
            {checksText}
          </dd>
        </div>
      </dl>
      {!compact && (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <button
            type="button"
            className="rounded-sm text-meta text-muted-foreground underline underline-offset-2 hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring"
            onClick={() => showDetails("checks")}
          >
            {copy.pullRequest.actions.viewChecks}
          </button>
          {reviewNeedsAttention && (
            <button
              type="button"
              className="rounded-sm text-meta text-muted-foreground underline underline-offset-2 hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring"
              onClick={() => showDetails("discussion")}
            >
              {copy.pullRequest.actions.viewReview}
            </button>
          )}
        </div>
      )}
    </section>
  );

  const cleanUp = onCleanUp && (
    <div className="space-y-1.5">
      <p className="text-meta text-muted-foreground">{copy.cleanUp.merged}</p>
      <Button
        variant="outline"
        size="sm"
        className="w-full"
        onClick={onCleanUp}
      >
        {copy.cleanUp.button}
      </Button>
    </div>
  );

  if (compact) {
    return (
      <div className="min-w-0 space-y-3 px-3 py-3">
        <header className="min-w-0 space-y-2">
          <div className="flex min-w-0 items-center justify-between gap-2">
            <span className="font-mono text-meta text-muted-foreground">
              #{pullRequest.number}
            </span>
            <div className="flex items-center gap-1.5">
              <StateChip badge={badge} />
              <ExpandSectionButton section="pull-request" />
            </div>
          </div>
          <h3 className="text-ui font-semibold break-words">
            {pullRequest.title}
          </h3>
          <p className="flex min-w-0 flex-wrap items-center gap-1.5 text-meta">
            {branches}
          </p>
        </header>

        {statusSummary}

        <div className="border-t border-hairline pt-2.5">
          <PullRequestActions
            worktreePath={worktreePath}
            pullRequest={pullRequest}
            mergeStatusId={mergeStatusId}
            compact
          />
        </div>
        {cleanUp}
      </div>
    );
  }

  return (
    <div className="mx-auto w-full min-w-0 max-w-[90rem] space-y-5 px-[clamp(0.875rem,3vw,2.375rem)] pt-6 pb-8">
      <header className="min-w-0 space-y-2.5">
        <div className="flex min-w-0 items-start justify-between gap-3">
          <h3 className="flex min-w-0 items-start gap-2.5 text-xl leading-snug font-semibold break-words">
            <GitPullRequestIcon
              aria-hidden
              weight="regular"
              className="mt-1.5 size-5 shrink-0 text-muted-foreground"
            />
            <span className="min-w-0">
              {pullRequest.title}{" "}
              <span className="font-normal text-muted-foreground">
                #{pullRequest.number}
              </span>
            </span>
          </h3>
          <Button
            variant="outline"
            size="sm"
            className="shrink-0"
            onClick={() => void openOnGitHub()}
          >
            {copy.pullRequest.openOnGitHub}
          </Button>
        </div>
        <p className="flex min-w-0 flex-wrap items-center gap-1.5 text-meta">
          <StateChip badge={badge} />
          {branches}
        </p>
      </header>

      {statusSummary}

      <FilterStrip
        label={copy.pullRequest.discussion.viewGroup}
        options={[
          {
            value: "discussion",
            label: `${copy.pullRequest.discussion.tab} (${discussionCount})`,
          },
          {
            value: "files",
            label: copy.pullRequest.files.tab,
          },
          {
            value: "checks",
            label: `${copy.pullRequest.discussion.checksTab} (${pullRequest.checks.length})`,
          },
        ]}
        value={subview}
        onChange={setSubview}
      />

      {subview === "files" ? (
        <PullRequestFiles
          key={JSON.stringify([
            worktreePath,
            pullRequest.number,
            pullRequest.headSha,
          ])}
          worktreePath={worktreePath}
          number={pullRequest.number}
          head={pullRequest.headSha}
        />
      ) : (
        // The side card holds the actions. The files view has no side card, so its diff keeps the full width.
        <div className="grid min-w-0 items-start gap-6 lg:grid-cols-[minmax(0,1fr)_minmax(13.25rem,15.625rem)]">
          <div ref={detailsContent} tabIndex={-1} className="min-w-0">
            {subview === "discussion" && (
              <PullRequestDiscussion
                worktreePath={worktreePath}
                number={pullRequest.number}
              />
            )}

            {subview === "checks" && (
              <section
                aria-labelledby="pull-request-checks"
                className="space-y-1"
              >
                <h4
                  id="pull-request-checks"
                  className="text-meta font-medium tracking-wide text-muted-foreground uppercase"
                >
                  {copy.pullRequest.checks.title}
                </h4>
                {pullRequest.checks.length === 0 ? (
                  <p className="text-meta text-muted-foreground">
                    {copy.pullRequest.checks.none}
                  </p>
                ) : (
                  <>
                    {counts.failed > 0 && hasFixAgent && (
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        title={copy.fixWithAi.hint}
                        onClick={() =>
                          void fixWithAgent(
                            worktreePath,
                            brokenChecksPrompt({
                              number: pullRequest.number,
                              title: pullRequest.title,
                              branch: pullRequest.headBranch,
                              checks: pullRequest.checks
                                .filter((check) => check.state === "failed")
                                .map((check) => ({
                                  name: check.name,
                                  url: check.detailsUrl,
                                })),
                            }),
                          )
                        }
                      >
                        <SparkleIcon aria-hidden />
                        {copy.fixWithAi.fixChecks}
                      </Button>
                    )}
                    <ul className="grid grid-cols-1 gap-1">
                      {sortChecks(pullRequest.checks).map((check, index) => (
                        <CheckRow
                          key={`${check.name}-${index}`}
                          worktreePath={worktreePath}
                          check={check}
                        />
                      ))}
                    </ul>
                  </>
                )}
              </section>
            )}
          </div>

          <aside className="min-w-0 overflow-hidden rounded-lg border border-hairline bg-card">
            <section className="space-y-2 px-3 py-2.5">
              <PullRequestActions
                worktreePath={worktreePath}
                pullRequest={pullRequest}
                mergeStatusId={mergeStatusId}
              />
            </section>
            {cleanUp && (
              <section className="border-t border-hairline px-3 py-2.5">
                {cleanUp}
              </section>
            )}
          </aside>
        </div>
      )}
    </div>
  );
}
