import {
  PlugsConnectedIcon,
  GitBranchIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";
import { useShallow } from "zustand/react/shallow";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import type { Checkout } from "@/remote/remote-contract";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import {
  remoteProjectName,
  remoteProjectMatches,
  remoteTaskName,
  remoteTaskMatches,
  type RemoteProjectTask,
} from "@/remote/remote-project-state";
import { useRemoteShells } from "@/remote/remote-terminal";
import { remoteCopy } from "@/ui-copy/remote";
import { remoteProjectCopy as copy } from "@/ui-copy/remote-project";
import { StateDot } from "@/workspace/worktrees/StateDot";

function useHostLabel(id: string) {
  return useRemoteStore(
    (state) =>
      state.hosts.find((host) => host.id === id)?.label ?? remoteCopy.host,
  );
}

export function RemoteProjectRow({
  entry,
  onOpen,
  useBranch = false,
}: {
  entry: Checkout;
  onOpen: (id: string) => void;
  useBranch?: boolean;
}) {
  const selected = useRemoteProjectState(
    (state) => state.selectedId === entry.id,
  );
  const host = useHostLabel(entry.hostId);
  const label =
    (useBranch && entry.checkout.branch) || remoteProjectName(entry);

  return (
    <li>
      <button
        type="button"
        data-nav-item
        aria-current={selected || undefined}
        title={entry.checkout.path}
        className={cn(
          "flex w-full min-w-0 items-center gap-1.5 rounded-md px-1.5 py-1 text-left text-ui hover:bg-sidebar-accent/50",
          selected && "bg-sidebar-accent",
        )}
        onClick={() => onOpen(entry.id)}
      >
        {useBranch ? (
          <GitBranchIcon
            aria-hidden="true"
            className="size-3.5 shrink-0 text-muted-foreground"
          />
        ) : (
          <PlugsConnectedIcon
            aria-hidden="true"
            className="size-3.5 shrink-0 text-muted-foreground"
          />
        )}
        <span className="grid min-w-0 gap-0.5">
          <span className="truncate">{label}</span>
          <span className="truncate text-meta text-muted-foreground">
            {copy.remoteLocation(host)}
          </span>
        </span>
      </button>
    </li>
  );
}

export function RemoteProjectTaskRow({ task }: { task: RemoteProjectTask }) {
  const host = useHostLabel(task.request.hostId);
  const failed = task.status === "failed";

  return (
    <li className="min-w-0 space-y-1 rounded-md px-1.5 py-1 text-ui">
      <div className="flex items-start gap-1.5">
        {failed ? (
          <WarningCircleIcon
            aria-hidden="true"
            className="mt-0.5 size-3.5 shrink-0 text-destructive"
          />
        ) : (
          <span className="mt-1.5">
            <StateDot state="creating" />
          </span>
        )}
        <span className="grid min-w-0 gap-0.5">
          <span className="truncate">{remoteTaskName(task)}</span>
          <span
            role="status"
            className={cn(
              "truncate text-meta text-muted-foreground",
              failed && "text-destructive",
            )}
          >
            {failed ? copy.failed : copy.preparing} · {host}
          </span>
        </span>
      </div>
      {failed && (
        <div className="space-y-1 pl-5">
          <p role="alert" className="wrap-anywhere text-meta text-destructive">
            {task.error}
          </p>
          <div className="flex flex-wrap gap-1">
            <Button
              size="xs"
              variant="outline"
              onClick={() => useRemoteProjectState.getState().retry(task.id)}
            >
              {remoteCopy.retry}
            </Button>
            <Button
              size="xs"
              variant="ghost"
              onClick={() => useRemoteProjectState.getState().dismiss(task.id)}
            >
              {remoteCopy.dismissPreview}
            </Button>
          </div>
        </div>
      )}
    </li>
  );
}

export function LinkedRemoteProjectRows({
  repoId,
  onOpen,
  query,
  activeOnly,
}: {
  repoId: string;
  onOpen: (id: string) => void;
  query: string;
  activeOnly: boolean;
}) {
  const running = useRemoteShells((s) => s.status);
  const entries = useRemoteStore(
    useShallow((s) => s.checkouts.filter((x) => x.linkedRepoId === repoId)),
  );
  const tasks = useRemoteProjectState(
    useShallow((s) =>
      s.tasks.filter(
        (x) => x.request.kind === "worktree" && x.request.repoId === repoId,
      ),
    ),
  );

  return (
    <>
      {entries
        .filter(
          (entry) =>
            (!activeOnly || running[entry.id]?.phase === "connected") &&
            remoteProjectMatches(entry, query),
        )
        .map((entry) => (
          <RemoteProjectRow
            key={entry.id}
            entry={entry}
            onOpen={onOpen}
            useBranch
          />
        ))}
      {tasks
        .filter((task) => remoteTaskMatches(task, query))
        .map((task) => (
          <RemoteProjectTaskRow key={task.id} task={task} />
        ))}
    </>
  );
}
