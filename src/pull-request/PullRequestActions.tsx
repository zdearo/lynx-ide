import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import {
  commands,
  type MergeMethod,
  type PullRequest,
  type PullRequestAction,
} from "@/bindings";
import { refreshWorktreeGit } from "@/changes/refresh-worktree-git";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { usePullRequestStore } from "@/pull-request/pull-request-store";
import { mergeAvailability } from "@/pull-request/pull-request-view";
import { copy } from "@/ui-copy";

const text = copy.pullRequest.actions;

/**
 * What can be done to the pull request now: merge, auto-merge, draft state, close or reopen. The compact view keeps
 * only merging (and marking a draft ready), the rest waits for the expanded view.
 */
export function PullRequestActions({
  worktreePath,
  pullRequest,
  compact = false,
  mergeStatusId,
}: {
  worktreePath: string;
  pullRequest: PullRequest;
  compact?: boolean;
  mergeStatusId: string;
}) {
  const [methods, setMethods] = useState<MergeMethod[]>([]);
  const [method, setMethod] = useState<MergeMethod | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const isOpen = pullRequest.state === "open";
  useEffect(() => {
    if (!isOpen) return;
    let cancelled = false;
    unwrap(commands.getMergeMethods(worktreePath))
      .then((allowed) => {
        if (cancelled) return;
        setMethods(allowed);
        setMethod((current) => current ?? allowed[0] ?? null);
      })
      .catch(() => {
        // The merge button then offers squash, which most repositories allow; GitHub says if not.
        if (!cancelled) {
          setMethods(["squash"]);
          setMethod((current) => current ?? "squash");
        }
      });
    return () => {
      cancelled = true;
    };
  }, [worktreePath, isOpen]);

  async function run(action: PullRequestAction, done: string) {
    setBusy(true);
    setError(null);
    try {
      await unwrap(
        commands.runPullRequestAction(
          worktreePath,
          pullRequest.number,
          action,
          pullRequest.headSha,
        ),
      );
      toast.success(done);
      await Promise.all([
        usePullRequestStore.getState().refresh(worktreePath),
        refreshWorktreeGit(worktreePath),
      ]);
      return true;
    } catch (caught) {
      setError(`${text.failed}: ${errorMessage(caught)}`);
      return false;
    } finally {
      setBusy(false);
    }
  }

  if (pullRequest.state === "merged") return null;

  if (pullRequest.state === "closed") {
    return (
      <div className="space-y-1.5">
        <Button
          variant="outline"
          size="sm"
          className="w-full"
          disabled={busy}
          onClick={() => void run({ kind: "reopen" }, text.reopened)}
        >
          {text.reopen}
        </Button>
        {error && (
          <p role="alert" className="text-meta break-words text-destructive">
            {error}
          </p>
        )}
      </div>
    );
  }

  const availability = mergeAvailability(pullRequest);

  return (
    <div className="space-y-2">
      {pullRequest.isDraft ? (
        <Button
          size="sm"
          className="w-full"
          disabled={busy}
          onClick={() => void run({ kind: "markReady" }, text.markedReady)}
        >
          {text.markReady}
        </Button>
      ) : (
        <div className="grid grid-cols-1 gap-1.5">
          <Select
            value={method ?? ""}
            onValueChange={(value) => {
              setMethod(methods.find((name) => name === value) ?? null);
            }}
            disabled={
              busy ||
              methods.length === 0 ||
              (!availability.now && !availability.auto)
            }
          >
            <SelectTrigger
              aria-label={text.methodLabel}
              className="w-full min-w-0"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {methods.map((name) => (
                <SelectItem key={name} value={name}>
                  {text.methods[name]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          {availability.now && method ? (
            <MergeNow
              key={JSON.stringify([
                worktreePath,
                pullRequest.number,
                pullRequest.headSha,
                pullRequest.baseBranch,
                method,
              ])}
              busy={busy}
              pullRequest={pullRequest}
              mergeStatusId={mergeStatusId}
              onMerge={() =>
                run({ kind: "merge", method, auto: false }, text.merged)
              }
            />
          ) : (
            <Button
              size="sm"
              className="w-full"
              disabled
              aria-describedby={mergeStatusId}
            >
              {text.merge}
            </Button>
          )}
        </div>
      )}

      {!compact && (availability.auto || pullRequest.autoMerge) && (
        <div>
          {pullRequest.autoMerge ? (
            <p className="text-meta text-muted-foreground">
              {text.autoMergeOn}
            </p>
          ) : (
            <Button
              variant="outline"
              size="sm"
              className="w-full"
              disabled={busy || method === null}
              onClick={() =>
                method &&
                void run(
                  { kind: "merge", method, auto: true },
                  text.autoMergeEnabled,
                )
              }
            >
              {text.autoMerge}
            </Button>
          )}
        </div>
      )}

      {!compact && (
        <div className="grid grid-cols-1 gap-1.5">
          {!pullRequest.isDraft && (
            <Button
              variant="ghost"
              size="sm"
              className="w-full"
              disabled={busy}
              onClick={() => void run({ kind: "markDraft" }, text.markedDraft)}
            >
              {text.markDraft}
            </Button>
          )}
          <Button
            variant="ghost"
            size="sm"
            className="w-full"
            disabled={busy}
            onClick={() => void run({ kind: "close" }, text.closed)}
          >
            {text.close}
          </Button>
        </div>
      )}

      {error && (
        <p role="alert" className="text-meta break-words text-destructive">
          {error}
        </p>
      )}
    </div>
  );
}

/** The confirmation belongs to one mergeable revision and method. A block removes it immediately. */
function MergeNow({
  busy,
  pullRequest,
  mergeStatusId,
  onMerge,
}: {
  busy: boolean;
  pullRequest: PullRequest;
  mergeStatusId: string;
  onMerge: () => Promise<boolean>;
}) {
  const [confirm, setConfirm] = useState(false);
  const mergeButton = useRef<HTMLButtonElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const wasConfirming = useRef(false);

  useEffect(() => {
    if (confirm) cancelButton.current?.focus();
    else if (wasConfirming.current) mergeButton.current?.focus();
    wasConfirming.current = confirm;
  }, [confirm]);

  if (!confirm) {
    return (
      <Button
        ref={mergeButton}
        size="sm"
        className="w-full"
        disabled={busy}
        aria-describedby={mergeStatusId}
        onClick={() => setConfirm(true)}
      >
        {text.merge}
      </Button>
    );
  }

  return (
    <div
      className="space-y-1.5"
      onKeyDown={(event) => {
        if (event.key === "Escape" && !busy) {
          event.preventDefault();
          event.stopPropagation();
          setConfirm(false);
        }
      }}
    >
      <p role="status" className="text-meta break-words text-diff-modified">
        {text.mergeWarning(pullRequest.number, pullRequest.baseBranch)}
      </p>
      <div className="flex flex-wrap gap-1.5">
        <Button
          size="sm"
          disabled={busy}
          onClick={() =>
            void onMerge().then((succeeded) => {
              if (succeeded) setConfirm(false);
            })
          }
        >
          {text.confirmMerge}
        </Button>
        <Button
          ref={cancelButton}
          variant="outline"
          size="sm"
          disabled={busy}
          onClick={() => setConfirm(false)}
        >
          {text.cancelMerge}
        </Button>
      </div>
    </div>
  );
}
