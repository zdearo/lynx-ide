import { useId, useState, type ReactNode } from "react";
import { FolderOpenIcon, PlusIcon } from "@phosphor-icons/react";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { errorMessage } from "@/lib/error-message";
import { useRemoteStore } from "@/remote/remote-ipc";
import { remoteCopy as copy } from "@/ui-copy/remote";

export function AddHostDialog({ compact = false }: { compact?: boolean }) {
  const labelId = useId();
  const aliasId = useId();
  const [label, setLabel] = useState("");
  const [alias, setAlias] = useState("");
  const [open, setOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  return (
    <Dialog
      open={open}
      onOpenChange={(value) => {
        if (!pending) setOpen(value);
      }}
    >
      <DialogTrigger asChild>
        {compact ? (
          <TooltipIconButton label={copy.addHost} size="icon-sm">
            <PlusIcon aria-hidden="true" />
          </TooltipIconButton>
        ) : (
          <Button variant="outline" size="sm">
            <PlusIcon aria-hidden="true" />
            {copy.addHost}
          </Button>
        )}
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{copy.addHost}</DialogTitle>
          <DialogDescription>{copy.hostExample}</DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (pending || !label.trim() || !alias.trim()) return;
            setPending(true);
            setError(undefined);
            void useRemoteStore
              .getState()
              .addHost(label.trim(), alias.trim())
              .then(
                () => {
                  setOpen(false);
                  setLabel("");
                  setAlias("");
                },
                (failure: unknown) => setError(errorMessage(failure)),
              )
              .finally(() => setPending(false));
          }}
        >
          <div className="grid gap-2">
            <Label htmlFor={labelId}>{copy.hostName}</Label>
            <Input
              id={labelId}
              required
              placeholder={copy.hostNamePlaceholder}
              value={label}
              onChange={(event) => setLabel(event.target.value)}
            />
          </div>
          <div className="grid gap-2">
            <Label htmlFor={aliasId}>{copy.alias}</Label>
            <Input
              id={aliasId}
              required
              spellCheck={false}
              autoCapitalize="none"
              placeholder={copy.aliasPlaceholder}
              value={alias}
              onChange={(event) => setAlias(event.target.value)}
            />
          </div>
          {error && (
            <p role="alert" className="text-ui text-destructive">
              {error}
            </p>
          )}
          <DialogFooter showCloseButton={false}>
            <Button
              type="button"
              variant="outline"
              disabled={pending}
              onClick={() => setOpen(false)}
            >
              {copy.cancel}
            </Button>
            <Button type="submit" disabled={pending}>
              {pending ? copy.adding : copy.addHost}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export interface RemoteDialogControl {
  open: boolean;
  onOpenChange(open: boolean): void;
  onCloseAutoFocus(event: Event): void;
}

export function OpenCheckoutDialog({
  hostId,
  hostLabel,
  control,
}: {
  hostId: string;
  hostLabel: string;
  control?: RemoteDialogControl;
}) {
  const inputId = useId();
  const [path, setPath] = useState("");
  const [localOpen, setLocalOpen] = useState(false);
  const open = control?.open ?? localOpen;
  const setOpen = control?.onOpenChange ?? setLocalOpen;
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  return (
    <Dialog
      open={open}
      onOpenChange={(value) => {
        if (!pending) setOpen(value);
      }}
    >
      {!control && (
        <DialogTrigger asChild>
          <Button variant="outline" size="sm">
            <FolderOpenIcon aria-hidden="true" />
            {copy.openCheckout}
          </Button>
        </DialogTrigger>
      )}
      <DialogContent onCloseAutoFocus={control?.onCloseAutoFocus}>
        <DialogHeader>
          <DialogTitle>{copy.openCheckout}</DialogTitle>
          <DialogDescription>
            {copy.openHint} <span className="font-medium">{hostLabel}</span>
          </DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (pending || !path.trim()) return;
            setError(undefined);
            setPending(true);
            void useRemoteStore
              .getState()
              .openCheckout(hostId, path.trim())
              .then(
                () => {
                  setOpen(false);
                  setPath("");
                },
                (failure: unknown) => setError(errorMessage(failure)),
              )
              .finally(() => setPending(false));
          }}
        >
          <div className="grid gap-2">
            <Label htmlFor={inputId}>{copy.path}</Label>
            <Input
              id={inputId}
              required
              spellCheck={false}
              autoCapitalize="none"
              placeholder={copy.pathPlaceholder}
              value={path}
              onChange={(event) => setPath(event.target.value)}
            />
          </div>
          {error && (
            <p role="alert" className="text-ui text-destructive">
              {error}
            </p>
          )}
          <DialogFooter showCloseButton={false}>
            <Button
              type="button"
              variant="outline"
              disabled={pending}
              onClick={() => setOpen(false)}
            >
              {copy.cancel}
            </Button>
            <Button type="submit" disabled={pending}>
              {pending ? copy.opening : copy.openCheckout}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function CreateRemoteWorktreeDialog({
  checkoutId,
}: {
  checkoutId: string;
}) {
  const branchId = useId();
  const pathId = useId();
  const [branch, setBranch] = useState("");
  const [path, setPath] = useState("");
  const [open, setOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  return (
    <Dialog
      open={open}
      onOpenChange={(value) => {
        if (!pending) setOpen(value);
      }}
    >
      <DialogTrigger asChild>
        <Button size="xs" variant="ghost">
          <PlusIcon aria-hidden="true" />
          {copy.newWorktree}
        </Button>
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{copy.newWorktree}</DialogTitle>
          <DialogDescription>{copy.worktreeHint}</DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (pending || !branch.trim() || !path.trim()) return;
            setError(undefined);
            setPending(true);
            void useRemoteStore
              .getState()
              .createWorktree(checkoutId, path.trim(), branch.trim())
              .then(
                () => {
                  setOpen(false);
                  setPath("");
                  setBranch("");
                },
                (failure: unknown) => setError(errorMessage(failure)),
              )
              .finally(() => setPending(false));
          }}
        >
          <div className="grid gap-2">
            <Label htmlFor={branchId}>{copy.newBranch}</Label>
            <Input
              id={branchId}
              required
              spellCheck={false}
              autoCapitalize="none"
              placeholder={copy.branchPlaceholder}
              value={branch}
              onChange={(event) => setBranch(event.target.value)}
            />
          </div>
          <div className="grid gap-2">
            <Label htmlFor={pathId}>{copy.path}</Label>
            <Input
              id={pathId}
              required
              spellCheck={false}
              autoCapitalize="none"
              placeholder={copy.pathPlaceholder}
              value={path}
              onChange={(event) => setPath(event.target.value)}
            />
          </div>
          {error && (
            <p role="alert" className="text-ui text-destructive">
              {error}
            </p>
          )}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={pending}
              onClick={() => setOpen(false)}
            >
              {copy.cancel}
            </Button>
            <Button type="submit" disabled={pending}>
              {pending ? copy.creatingWorktree : copy.createWorktree}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function ConfirmRemoteAction({
  label,
  title,
  description,
  disabled,
  onAction,
  control,
}: {
  label: string;
  title: string;
  description: string;
  disabled?: boolean;
  onAction: () => void;
  control?: RemoteDialogControl;
}) {
  return (
    <AlertDialog open={control?.open} onOpenChange={control?.onOpenChange}>
      {!control && (
        <AlertDialogTrigger asChild>
          <Button size="xs" variant="ghost" disabled={disabled}>
            {label}
          </Button>
        </AlertDialogTrigger>
      )}
      <AlertDialogContent onCloseAutoFocus={control?.onCloseAutoFocus}>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{copy.cancel}</AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            disabled={disabled}
            onClick={onAction}
          >
            {label}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

export function RemoteProblem({
  message,
  children,
}: {
  message: string;
  children?: ReactNode;
}) {
  return (
    <div
      role="alert"
      className="flex flex-wrap items-center gap-2 border-b border-hairline bg-destructive/10 px-3 py-2 text-ui text-destructive"
    >
      <p className="min-w-0 flex-1 break-words">{message}</p>
      {children}
    </div>
  );
}
