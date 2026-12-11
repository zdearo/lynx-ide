import { useId, useState, type ReactNode } from "react";
import { PlusIcon } from "@phosphor-icons/react";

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
import { RemoteHostSetup } from "@/remote/RemoteHostSetup";
import { errorMessage } from "@/lib/error-message";
import type { Host } from "@/remote/remote-contract";
import { useRemoteStore } from "@/remote/remote-ipc";
import { remoteCopy as copy } from "@/ui-copy/remote";

export function AddHostDialog({ compact = false }: { compact?: boolean }) {
  const labelId = useId();
  const aliasId = useId();
  const directoryId = useId();
  const [label, setLabel] = useState("");
  const [alias, setAlias] = useState("");
  const [directory, setDirectory] = useState("");
  const [open, setOpen] = useState(false);
  const [step, setStep] = useState<1 | 2>(1);
  const [busy, setBusy] = useState(false);
  const finish = async () => {
    await useRemoteStore
      .getState()
      .addHost(label.trim(), alias.trim(), true, directory.trim());
    setOpen(false);
    setStep(1);
    setLabel("");
    setAlias("");
    setDirectory("");
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(value) => {
        if (busy) return;
        setOpen(value);
        if (!value) setStep(1);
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
      <DialogContent
        showCloseButton={!busy}
        className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-md"
      >
        <DialogHeader>
          <p className="text-meta text-muted-foreground">
            {copy.setup.step(step)}
          </p>
          <DialogTitle>
            {step === 1 ? copy.addHost : copy.setup.title}
          </DialogTitle>
          <DialogDescription className="break-words">
            {step === 1
              ? copy.hostExample
              : copy.setup.description(alias.trim())}
          </DialogDescription>
        </DialogHeader>
        {step === 2 ? (
          <RemoteHostSetup
            alias={alias.trim()}
            onBack={() => setStep(1)}
            onBusyChange={setBusy}
            onReady={finish}
            finishLabel={copy.addHost}
          />
        ) : (
          <form
            className="grid gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              if (label.trim() && alias.trim()) setStep(2);
            }}
          >
            <div className="grid gap-2">
              <Label htmlFor={labelId}>{copy.hostName}</Label>
              <Input
                id={labelId}
                required
                maxLength={80}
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
                maxLength={253}
                spellCheck={false}
                autoCapitalize="none"
                placeholder={copy.aliasPlaceholder}
                value={alias}
                onChange={(event) => setAlias(event.target.value)}
              />
            </div>
            <ServerDirectoryField
              id={directoryId}
              value={directory}
              onChange={setDirectory}
            />
            <DialogFooter showCloseButton={false}>
              <Button
                type="button"
                variant="outline"
                onClick={() => setOpen(false)}
              >
                {copy.cancel}
              </Button>
              <Button type="submit" disabled={!label.trim() || !alias.trim()}>
                {copy.setup.continue}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}

function ServerDirectoryField({
  id,
  value,
  onChange,
}: {
  id: string;
  value: string;
  onChange(value: string): void;
}) {
  return (
    <div className="grid gap-2">
      <Label htmlFor={id}>{copy.serverDirectory}</Label>
      <Input
        id={id}
        value={value}
        maxLength={4096}
        spellCheck={false}
        autoCapitalize="none"
        aria-describedby={`${id}-description`}
        placeholder={copy.serverDirectoryPlaceholder}
        onChange={(event) => onChange(event.target.value)}
      />
      <p id={`${id}-description`} className="text-meta text-muted-foreground">
        {copy.serverDirectoryDescription}
      </p>
    </div>
  );
}

export function EditServerDirectoryDialog({
  host,
  control,
}: {
  host: Host;
  control: RemoteDialogControl;
}) {
  const id = useId();
  const [directory, setDirectory] = useState(host.serverDirectory ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const submit = async () => {
    setBusy(true);
    setError(undefined);
    try {
      await useRemoteStore
        .getState()
        .setServerDirectory(host.id, directory.trim());
      control.onOpenChange(false);
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open={control.open}
      onOpenChange={(open) => {
        if (!busy) control.onOpenChange(open);
      }}
    >
      <DialogContent
        showCloseButton={!busy}
        onCloseAutoFocus={control.onCloseAutoFocus}
      >
        <DialogHeader>
          <DialogTitle>{copy.editServerDirectory}</DialogTitle>
          <DialogDescription>{host.label}</DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            void submit();
          }}
        >
          <ServerDirectoryField
            id={id}
            value={directory}
            onChange={setDirectory}
          />
          {error && (
            <p role="alert" className="text-ui text-destructive">
              {error}
            </p>
          )}
          <DialogFooter showCloseButton={false}>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={() => control.onOpenChange(false)}
            >
              {copy.cancel}
            </Button>
            <Button type="submit" disabled={busy}>
              {copy.saveServerDirectory}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function PrepareHostDialog({
  alias,
  control,
  onReady,
}: {
  alias: string;
  control: RemoteDialogControl;
  onReady: () => Promise<void>;
}) {
  const [busy, setBusy] = useState(false);
  return (
    <Dialog
      open={control.open}
      onOpenChange={(open) => {
        if (!busy) control.onOpenChange(open);
      }}
    >
      <DialogContent
        className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-md"
        showCloseButton={!busy}
        onCloseAutoFocus={control.onCloseAutoFocus}
      >
        <DialogHeader>
          <DialogTitle>{copy.setup.title}</DialogTitle>
          <DialogDescription className="break-words">
            {copy.setup.description(alias)}
          </DialogDescription>
        </DialogHeader>
        {control.open && (
          <RemoteHostSetup
            alias={alias}
            finishLabel={copy.setup.done}
            onBusyChange={setBusy}
            onReady={onReady}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}

export interface RemoteDialogControl {
  open: boolean;
  onOpenChange(open: boolean): void;
  onCloseAutoFocus(event: Event): void;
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
