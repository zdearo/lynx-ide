import { useEffect, useState } from "react";
import { BrowserIcon } from "@phosphor-icons/react";

import { commands } from "@/bindings";
import { useBrowserStore } from "@/browser/browser-store";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { useDialogStore } from "@/dialog-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { unwrapRemote } from "@/remote/remote-result";
import { remoteCopy as copy } from "@/ui-copy/remote";
import { worktreeLabel } from "@/workspace/worktrees/worktree-label";

/**
 * The ports a remote worktree's processes hold open on its host. Opening one
 * forwards it through the host connection and shows it as the worktree's page.
 */
export function WorktreePreviewDialog() {
  const worktree = useDialogStore((state) => state.worktreePreviewFor);
  const close = () => useDialogStore.getState().askWorktreePreview(null);
  const [ports, setPorts] = useState<number[] | null>(null);
  const [error, setError] = useState<string | undefined>(undefined);
  const [opening, setOpening] = useState(false);

  const path = worktree?.path;
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (!path) return;
    let current = true;
    unwrapRemote(commands.remoteWorktreePorts(path)).then(
      (found) => current && setPorts(found),
      (caught: unknown) => {
        if (!current) return;
        setPorts([]);
        setError(errorMessage(caught));
      },
    );
    return () => {
      current = false;
    };
  }, [path, attempt]);

  if (!worktree) return null;
  const label = worktreeLabel(worktree).text;

  async function open(port: number) {
    if (!worktree || opening) return;
    setOpening(true);
    setError(undefined);
    try {
      const page = await unwrapRemote(
        commands.remoteWorktreePreviewOpen(worktree.path, port),
      );
      const state = await unwrap(commands.browserPageShow(page.id));
      useBrowserStore.getState().apply(state);
      close();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setOpening(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{copy.worktreePreviewTitle(label)}</DialogTitle>
          <DialogDescription>{copy.worktreePreviewBody}</DialogDescription>
        </DialogHeader>
        {error && (
          <p role="alert" className="text-meta break-words text-destructive">
            {copy.worktreePreviewFailed}: {error}
          </p>
        )}
        {ports === null ? (
          <p role="status" className="text-ui text-muted-foreground">
            {copy.worktreePreviewLoading}
          </p>
        ) : ports.length === 0 ? (
          <p className="text-ui text-muted-foreground">
            {copy.worktreePreviewNone}
          </p>
        ) : (
          <ul className="divide-y divide-hairline rounded-lg border border-hairline">
            {ports.map((port) => (
              <li
                key={port}
                className="flex items-center justify-between gap-3 px-3 py-2"
              >
                <span className="font-mono text-ui">
                  {copy.remoteAddress(port)}
                </span>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  disabled={opening}
                  onClick={() => void open(port)}
                >
                  <BrowserIcon aria-hidden="true" />
                  {copy.worktreePreviewOpen}
                </Button>
              </li>
            ))}
          </ul>
        )}
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            onClick={() => {
              setError(undefined);
              setAttempt((n) => n + 1);
            }}
            disabled={ports === null}
          >
            {copy.worktreePreviewRefresh}
          </Button>
          <Button type="button" variant="outline" onClick={close}>
            {copy.cancel}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
