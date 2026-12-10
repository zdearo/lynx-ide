import { WarningCircleIcon } from "@phosphor-icons/react";
import { useShallow } from "zustand/react/shallow";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import {
  remoteTaskName,
  type RemoteProjectTask,
} from "@/remote/remote-project-state";
import { remoteCopy } from "@/ui-copy/remote";
import { remoteProjectCopy as copy } from "@/ui-copy/remote-project";
import { StateDot } from "@/workspace/worktrees/StateDot";

function useHostLabel(id: string) {
  return useRemoteStore(
    (state) =>
      state.hosts.find((host) => host.id === id)?.label ?? remoteCopy.host,
  );
}

export function RemoteProjectTaskRow({ task }: { task: RemoteProjectTask }) {
  const host = useHostLabel(task.request.hostId);
  const failed = task.status === "failed";

  return (
    <li className="min-w-0 space-y-1 rounded-md py-1 pr-2 pl-7 text-ui">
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

export function LinkedRemotePreparationRows({ repoId }: { repoId: string }) {
  const tasks = useRemoteProjectState(
    useShallow((s) =>
      s.tasks.filter(
        (task) =>
          task.request.kind === "worktree" && task.request.repoId === repoId,
      ),
    ),
  );
  return (
    <>
      {tasks.map((task) => (
        <RemoteProjectTaskRow key={task.id} task={task} />
      ))}
    </>
  );
}
