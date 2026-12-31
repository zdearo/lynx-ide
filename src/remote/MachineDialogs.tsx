import { useEffect, useState } from "react";

import { commands, type HostSession } from "@/bindings";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { errorMessage } from "@/lib/error-message";
import { stopHostChat, useHostChats } from "@/remote/host-chats";
import { MachineAccounts } from "@/remote/MachineAccounts";
import type { Host } from "@/remote/remote-contract";
import type { RemoteDialogControl } from "@/remote/RemoteForms";
import { useRemoteStore } from "@/remote/remote-ipc";
import { unwrapRemote } from "@/remote/remote-result";
import { forgetRemoteShell, remoteHostShellId } from "@/remote/remote-terminal";
import { machineCopy as copy } from "@/ui-copy/machines";

export function CopyAccountsDialog({
  host,
  control,
}: {
  host: Host;
  control: RemoteDialogControl;
}) {
  return (
    <Dialog open={control.open} onOpenChange={control.onOpenChange}>
      <DialogContent onCloseAutoFocus={control.onCloseAutoFocus}>
        <DialogHeader>
          <DialogTitle>{copy.copy}</DialogTitle>
          <DialogDescription>{host.label}</DialogDescription>
        </DialogHeader>
        {control.open && <MachineAccounts alias={host.alias} />}
      </DialogContent>
    </Dialog>
  );
}

/** The host's terminals, read when a dialog that would end them opens. */
function useHostTerminals(hostId: string, open: boolean) {
  const [terminals, setTerminals] = useState<HostSession[]>([]);
  useEffect(() => {
    if (!open) return;
    let current = true;
    unwrapRemote(commands.remoteHostSessions(hostId)).then(
      (found) => current && setTerminals(found),
      () => current && setTerminals([]),
    );
    return () => {
      current = false;
    };
  }, [hostId, open]);
  return terminals;
}

export function UpdateServerDialog({
  host,
  control,
}: {
  host: Host;
  control: RemoteDialogControl;
}) {
  const chats = useHostChats(host.id);
  const terminals = useHostTerminals(host.id, control.open);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();

  async function update() {
    setBusy(true);
    setError(undefined);
    try {
      chats.forEach(stopHostChat);
      await unwrapRemote(commands.remoteHostServerUpdate(host.id));
      void useRemoteStore.getState().refreshHostStatus();
      control.onOpenChange(false);
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open={control.open}
      onOpenChange={(open) => !busy && control.onOpenChange(open)}
    >
      <DialogContent
        showCloseButton={!busy}
        onCloseAutoFocus={control.onCloseAutoFocus}
      >
        <DialogHeader>
          <DialogTitle>{copy.updateTitle}</DialogTitle>
          <DialogDescription>
            {copy.updateBody(terminals.length, chats.length)}
          </DialogDescription>
        </DialogHeader>
        {error && (
          <p role="alert" className="text-meta break-words text-destructive">
            {error}
          </p>
        )}
        <DialogFooter showCloseButton={false}>
          <Button
            variant="outline"
            disabled={busy}
            onClick={() => control.onOpenChange(false)}
          >
            {copy.cancel}
          </Button>
          <Button disabled={busy} onClick={() => void update()}>
            {copy.update}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function RemoveMachineDialog({
  host,
  control,
}: {
  host: Host;
  control: RemoteDialogControl;
}) {
  const chats = useHostChats(host.id);
  const terminals = useHostTerminals(host.id, control.open);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<{ stop: boolean; error: string }>();
  const running = chats.length + terminals.length > 0;

  async function remove(stop: boolean, force: boolean) {
    setBusy(true);
    setFailed(undefined);
    try {
      if (stop) chats.forEach(stopHostChat);
      await useRemoteStore.getState().removeHost(host.id, stop, force);
      forgetRemoteShell(remoteHostShellId(host.id));
      control.onOpenChange(false);
    } catch (failure) {
      setFailed({ stop, error: errorMessage(failure) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open={control.open}
      onOpenChange={(open) => !busy && control.onOpenChange(open)}
    >
      <DialogContent
        className="sm:max-w-md"
        showCloseButton={!busy}
        onCloseAutoFocus={control.onCloseAutoFocus}
      >
        <DialogHeader>
          <DialogTitle>{copy.removeTitle}</DialogTitle>
          <DialogDescription>{copy.removeBody}</DialogDescription>
        </DialogHeader>
        {running && (
          <div className="grid gap-1">
            <p className="text-ui">{copy.removeRunning}</p>
            <ul className="max-h-40 overflow-y-auto text-meta text-muted-foreground">
              {chats.map((chat) => (
                <li key={chat.id} className="truncate">
                  {chat.kind === "worker" ? copy.worker : copy.chat}:{" "}
                  {chat.title}
                </li>
              ))}
              {terminals.map((terminal) => (
                <li key={terminal.id} className="truncate">
                  {copy.terminal}: {terminal.cwd}
                </li>
              ))}
            </ul>
          </div>
        )}
        {failed && (
          <div role="alert" className="grid gap-1">
            <p className="text-meta break-words text-destructive">
              {failed.error}
            </p>
            <Button
              variant="destructive"
              size="sm"
              className="justify-self-start"
              disabled={busy}
              onClick={() => void remove(failed.stop, true)}
            >
              {copy.removeAnyway}
            </Button>
          </div>
        )}
        <DialogFooter showCloseButton={false}>
          <Button
            variant="outline"
            disabled={busy}
            onClick={() => control.onOpenChange(false)}
          >
            {copy.cancel}
          </Button>
          {running && (
            <Button
              variant="outline"
              disabled={busy}
              onClick={() => void remove(false, false)}
            >
              {copy.removeLeave}
            </Button>
          )}
          <Button
            variant="destructive"
            disabled={busy}
            onClick={() => void remove(running, false)}
          >
            {running ? copy.stopAndRemove : copy.remove}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
