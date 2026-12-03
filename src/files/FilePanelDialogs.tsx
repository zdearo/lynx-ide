import { useState, type FormEvent } from "react";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { Button } from "@/components/ui/button";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { quoteFilePath } from "@/files/file-actions";
import { useTerminalStore } from "@/terminal/terminal-store";
import { agentNameOf } from "@/team/team-store";
import { useEditorStore } from "@/editor/editor-store";
import { copy } from "@/ui-copy";

export function CreatePathDialog({
  worktree,
  directory,
  folder,
  close,
  created,
  rename,
}: {
  worktree: string;
  directory: string;
  folder: boolean;
  rename?: string;
  close: () => void;
  created: (path: string, folder: boolean) => void;
}) {
  const [name, setName] = useState(rename?.split("/").at(-1) ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (busy || !name.trim()) return;
    setBusy(true);
    try {
      if (rename) {
        const editing = useEditorStore
          .getState()
          .files[worktree]?.find((file) => file.path === rename);
        if (editing?.dirty || editing?.saving || editing?.conflict)
          throw new Error(copy.files.renameBusy);
      }
      const path = await unwrap(
        rename
          ? commands.renameWorktreeFile(worktree, rename, name)
          : commands.createWorktreePath(worktree, directory, name, folder),
      );
      created(path, folder);
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
    >
      <DialogContent>
        <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-4">
          <DialogHeader>
            <DialogTitle>
              {rename
                ? copy.files.rename
                : folder
                  ? copy.files.newFolder
                  : copy.files.newFile}
            </DialogTitle>
            <DialogDescription>
              {directory ? copy.files.scoped(directory) : copy.files.tree}
            </DialogDescription>
          </DialogHeader>
          <Input
            autoFocus
            aria-label={copy.files.name}
            value={name}
            onChange={(e) => setName(e.target.value)}
            disabled={busy}
          />
          {error && (
            <p role="alert" className="text-destructive text-ui">
              {error}
            </p>
          )}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={close}
            >
              {copy.files.cancel}
            </Button>
            <Button type="submit" disabled={busy || !name.trim()}>
              {rename ? copy.files.rename : copy.files.create}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function SendPathDialog({
  worktree,
  path,
  close,
}: {
  worktree: string;
  path: string;
  close: () => void;
}) {
  const sessions = useTerminalStore((store) => store.sessions);
  const agents = sessions.filter(
    (s) => s.worktreePath === worktree && s.running && s.harness,
  );
  const [target, setTarget] = useState("");
  const [busy, setBusy] = useState(false);
  async function insert(e: FormEvent) {
    e.preventDefault();
    if (busy || !agents.some((s) => s.id === target)) return;
    const quoted = quoteFilePath(path);
    if (!quoted) {
      toast.error(copy.files.unsafeTerminalPath);
      return;
    }
    setBusy(true);
    try {
      await unwrap(commands.writeTerminal(target, `${quoted} `));
      toast.success(copy.files.inserted);
      close();
    } catch (e) {
      toast.error(copy.files.insertFailed, { description: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
    >
      <DialogContent>
        <form onSubmit={(e) => void insert(e)} className="flex flex-col gap-4">
          <DialogHeader>
            <DialogTitle>{copy.files.sendToAgent}</DialogTitle>
            <DialogDescription className="break-all font-mono">
              {path}
            </DialogDescription>
          </DialogHeader>
          {agents.length ? (
            <select
              aria-label={copy.files.selectAgent}
              className="h-9 w-full rounded-md border bg-background px-2 text-ui"
              value={target}
              onChange={(e) => setTarget(e.target.value)}
              disabled={busy}
            >
              <option value="">{copy.files.selectAgent}</option>
              {agents.map((s, i) => (
                <option key={s.id} value={s.id}>
                  {s.title || (s.harness ? agentNameOf(s.harness) : "")} ·{" "}
                  {i + 1}
                </option>
              ))}
            </select>
          ) : (
            <p className="text-muted-foreground text-ui">
              {copy.files.selectAgent}
            </p>
          )}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={close}
            >
              {copy.files.cancel}
            </Button>
            <Button type="submit" disabled={!target || busy}>
              {copy.files.insertPath}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function DeleteFileDialog({
  worktree,
  path,
  close,
  deleted,
}: {
  worktree: string;
  path: string;
  close: () => void;
  deleted: (path: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function confirm() {
    if (busy) return;
    const opened = useEditorStore
      .getState()
      .files[worktree]?.find((entry) => entry.path === path);
    if (opened?.dirty || opened?.saving || opened?.conflict) {
      setError(copy.files.deleteBusy);
      return;
    }
    setBusy(true);
    setError("");
    try {
      await unwrap(commands.deleteWorktreeFile(worktree, path));
      deleted(path);
      close();
    } catch (error) {
      setError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }
  return (
    <AlertDialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
    >
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>
            {copy.files.deleteTitle(path.split("/").at(-1) ?? path)}
          </AlertDialogTitle>
          <AlertDialogDescription>
            <span className="block break-all font-mono mb-1">{path}</span>
            {copy.files.deleteBody}
          </AlertDialogDescription>
        </AlertDialogHeader>
        {error && (
          <p role="alert" className="text-destructive text-ui">
            {error}
          </p>
        )}
        <AlertDialogFooter>
          <AlertDialogCancel disabled={busy}>
            {copy.files.cancel}
          </AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            disabled={busy}
            onClick={(event) => {
              event.preventDefault();
              void confirm();
            }}
          >
            {copy.files.deletePermanent}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
