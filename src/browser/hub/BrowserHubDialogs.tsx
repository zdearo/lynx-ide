import { useState, type FormEvent } from "react";
import { toast } from "sonner";

import type { BrowserInstanceInfo } from "@/bindings";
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
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { errorMessage } from "@/lib/error-message";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import { browserHubCopy } from "@/ui-copy/browser-hub";

const copy = browserHubCopy.browserHub;

export function BrowserRenameDialog({
  instance,
  onClose,
}: {
  instance: BrowserInstanceInfo;
  onClose: () => void;
}) {
  const renameInstance = useBrowserRegistry((state) => state.renameInstance);
  const [name, setName] = useState(instance.title);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const title = name.trim();
    if (title === "") {
      setError(copy.rename.emptyName);
      return;
    }
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await renameInstance(instance.id, title);
      onClose();
    } catch (failure) {
      setError(errorMessage(failure) || copy.rename.failed);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent className="sm:max-w-md">
        <form onSubmit={(event) => void submit(event)} className="grid gap-4">
          <DialogHeader>
            <DialogTitle>{copy.rename.title}</DialogTitle>
            <DialogDescription>{copy.rename.description}</DialogDescription>
          </DialogHeader>
          <div className="grid gap-1.5">
            <Label htmlFor="browser-rename-name">{copy.rename.label}</Label>
            <Input
              id="browser-rename-name"
              value={name}
              maxLength={200}
              autoComplete="off"
              autoFocus
              placeholder={copy.rename.placeholder}
              aria-invalid={error !== null}
              onChange={(event) => {
                setName(event.target.value);
                setError(null);
              }}
            />
            {error !== null && (
              <p role="alert" className="text-meta text-destructive">
                {error}
              </p>
            )}
          </div>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={onClose}
            >
              {copy.rename.cancel}
            </Button>
            <Button type="submit" disabled={busy}>
              {busy ? copy.rename.saving : copy.rename.save}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function BrowserCloseDialog({
  instance,
  onClose,
  onClosed,
}: {
  instance: BrowserInstanceInfo;
  onClose: () => void;
  onClosed: (instanceId: string) => void;
}) {
  const closeInstance = useBrowserRegistry((state) => state.closeInstance);
  const [busy, setBusy] = useState(false);
  const title = instance.title || copy.card.untitled;

  async function close() {
    if (busy) return;
    setBusy(true);
    try {
      await closeInstance(instance.id);
      onClosed(instance.id);
    } catch (failure) {
      toast.error(copy.close.failed, {
        description: errorMessage(failure),
      });
      setBusy(false);
    }
  }

  return (
    <AlertDialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{copy.close.title(title)}</AlertDialogTitle>
          <AlertDialogDescription>{copy.close.body}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel disabled={busy}>
            {copy.close.cancel}
          </AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            disabled={busy}
            onClick={(event) => {
              event.preventDefault();
              void close();
            }}
          >
            {busy ? copy.close.closing : copy.close.confirm}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
