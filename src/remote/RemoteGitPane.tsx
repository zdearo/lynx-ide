import { useEffect, useState } from "react";
import { ArrowsClockwiseIcon, GitBranchIcon } from "@phosphor-icons/react";

import { commands } from "@/bindings";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/error-message";
import { type Checkout } from "@/remote/remote-contract";
import {
  CreateRemoteWorktreeDialog,
  RemoteProblem,
} from "@/remote/RemoteForms";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { unwrapRemote } from "@/remote/remote-result";
import { useRemoteStore } from "@/remote/remote-ipc";
import { diffKey } from "@/remote/remote-store";
import { remoteCopy as copy } from "@/ui-copy/remote";

export function RemoteGitPane({ workspace }: { workspace: Checkout }) {
  const { id } = workspace;
  const changes = useRemoteStore((s) => s.git[id]);
  const trees = useRemoteStore((s) => s.worktrees[id]);
  const [selection, setSelection] = useState<{
    file: string;
    staged: boolean;
  }>();
  const [opening, setOpening] = useState<string>();
  const [error, setError] = useState<string>();
  const diff = useRemoteStore((s) =>
    selection
      ? s.diffs[diffKey(id, selection.file, selection.staged)]
      : undefined,
  );

  useEffect(() => {
    void useRemoteStore.getState().refreshGit(id);
  }, [id]);

  const show = (file: string, staged: boolean) => {
    setSelection({ file, staged });
    void useRemoteStore.getState().loadDiff(id, file, staged);
  };

  return (
    <div className="grid h-full min-h-0 grid-rows-[minmax(8rem,55%)_minmax(0,1fr)] sm:grid-cols-[minmax(14rem,20rem)_minmax(0,1fr)] sm:grid-rows-1">
      <section className="min-h-0 min-w-0 overflow-y-auto border-b border-hairline bg-sidebar sm:border-r sm:border-b-0">
        <header className="sticky top-0 z-10 flex flex-wrap items-center justify-between gap-2 border-b border-hairline bg-sidebar px-3 py-2">
          <h3 className="text-ui font-medium">{copy.changes}</h3>
          <Button
            variant="ghost"
            size="xs"
            onClick={() => {
              void useRemoteStore.getState().refreshGit(id);
              if (selection)
                void useRemoteStore
                  .getState()
                  .loadDiff(id, selection.file, selection.staged);
            }}
          >
            <ArrowsClockwiseIcon aria-hidden="true" />
            {copy.refresh}
          </Button>
        </header>
        {changes?.phase === "loading" && (
          <p
            role="status"
            className="px-3 py-2 text-meta text-muted-foreground"
          >
            {copy.load}
          </p>
        )}
        {changes?.phase === "error" && (
          <RemoteProblem message={changes.error} />
        )}
        {changes?.phase === "ready" && changes.data.length === 0 && (
          <p className="p-3 text-meta text-muted-foreground">{copy.clean}</p>
        )}
        {changes?.data && (
          <ul className="space-y-2.5 px-3 py-2">
            {changes.data.map((entry) => (
              <li key={entry.path} className="space-y-1">
                <p
                  title={entry.originalPath ?? entry.path}
                  className="truncate text-ui"
                >
                  {entry.path}
                </p>
                <div className="flex flex-wrap gap-1">
                  {entry.indexStatus !== " " && entry.indexStatus !== "?" && (
                    <Button
                      variant="outline"
                      size="xs"
                      aria-pressed={
                        selection?.file === entry.path && selection.staged
                      }
                      onClick={() => show(entry.path, true)}
                    >
                      {copy.staged} · {entry.indexStatus}
                    </Button>
                  )}
                  {entry.worktreeStatus !== " " && (
                    <Button
                      variant="outline"
                      size="xs"
                      aria-pressed={
                        selection?.file === entry.path && !selection.staged
                      }
                      onClick={() => show(entry.path, false)}
                    >
                      {copy.unstaged} · {entry.worktreeStatus}
                    </Button>
                  )}
                </div>
              </li>
            ))}
          </ul>
        )}
        <div className="flex flex-wrap items-center justify-between gap-2 border-y border-hairline px-3 py-2">
          <h3 className="text-ui font-medium">{copy.worktrees}</h3>
          <CreateRemoteWorktreeDialog checkoutId={id} />
        </div>
        {trees?.phase === "loading" && (
          <p
            role="status"
            className="px-3 py-2 text-meta text-muted-foreground"
          >
            {copy.load}
          </p>
        )}
        {trees?.phase === "error" && <RemoteProblem message={trees.error} />}
        {error && <RemoteProblem message={error} />}
        {trees?.phase === "ready" && trees.data.length === 0 && (
          <p className="p-3 text-meta text-muted-foreground">
            {copy.noWorktrees}
          </p>
        )}
        <ul className="space-y-1.5 px-2 py-2">
          {trees?.data?.map((tree) => (
            <li key={tree.path}>
              <Button
                variant="ghost"
                className="h-auto w-full justify-start px-2 py-1.5 text-left"
                title={tree.path}
                disabled={tree.bare || tree.prunable || !!opening}
                aria-current={
                  workspace.checkout.path === tree.path || undefined
                }
                onClick={() => {
                  if (workspace.checkout.path === tree.path) return;
                  setError(undefined);
                  setOpening(tree.path);
                  void unwrapRemote(
                    commands.remoteProjectWorktreeOpen(id, tree.path),
                  )
                    .then((checkout) => {
                      const stored = useRemoteStore
                        .getState()
                        .recordCheckout(checkout);
                      const projects = useRemoteProjectState.getState();
                      if (stored && projects.selectedId === id)
                        projects.select(checkout.id);
                    })
                    .catch((failure: unknown) =>
                      setError(errorMessage(failure)),
                    )
                    .finally(() => setOpening(undefined));
                }}
              >
                <GitBranchIcon aria-hidden="true" />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-ui">
                    {tree.branch ?? tree.path}
                  </span>
                  {tree.branch && (
                    <span className="block truncate text-meta text-muted-foreground">
                      {tree.path}
                    </span>
                  )}
                </span>
              </Button>
            </li>
          ))}
        </ul>
      </section>
      <section
        aria-label={copy.changes}
        className="min-h-0 min-w-0 overflow-auto"
      >
        {selection && (
          <h3 className="truncate border-b border-hairline bg-sidebar px-3 py-2 text-ui">
            {selection.file}
          </h3>
        )}
        {diff?.phase === "loading" && (
          <p role="status" className="p-3 text-ui text-muted-foreground">
            {copy.load}
          </p>
        )}
        {diff?.phase === "error" && <RemoteProblem message={diff.error} />}
        {diff?.phase === "ready" &&
          (diff.data.trim() ? (
            <pre className="p-3 font-mono text-nested">{diff.data}</pre>
          ) : (
            <p className="p-3 text-ui text-muted-foreground">{copy.noDiff}</p>
          ))}
      </section>
    </div>
  );
}
