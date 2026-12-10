import { useEffect, useRef, useState } from "react";
import { TerminalWindowIcon } from "@phosphor-icons/react";

import { Button } from "@/components/ui/button";
import {
  attachRemoteShell,
  connectRemoteHostShell,
  connectRemoteShell,
  disconnectRemoteShell,
  remoteHostShellId,
  useRemoteShells,
} from "@/remote/remote-terminal";
import { remoteCopy as copy } from "@/ui-copy/remote";

export function RemoteTerminalPane(
  target: { checkoutId: string } | { hostId: string },
) {
  const hostId = "hostId" in target ? target.hostId : null;
  const id =
    "checkoutId" in target
      ? target.checkoutId
      : remoteHostShellId(target.hostId);
  const slot = useRef<HTMLDivElement>(null);
  const shell = useRemoteShells((s) => s.status[id]);
  const [version, setVersion] = useState(0);

  useEffect(() => {
    if (slot.current) return attachRemoteShell(id, slot.current);
  }, [id, version]);

  return (
    <section className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-hairline bg-sidebar px-3 py-2">
        <span role="status" className="text-meta text-muted-foreground">
          {shell
            ? copy.shellPhase[shell.phase]
            : hostId
              ? copy.hostShellHint
              : copy.shellHint}
        </span>
        {shell?.mayDisconnect ? (
          <Button
            variant="outline"
            size="sm"
            onClick={() => void disconnectRemoteShell(id)}
          >
            {copy.closeShell}
          </Button>
        ) : (
          <Button
            size="sm"
            disabled={shell?.phase === "stopping"}
            onClick={() => {
              if (!slot.current) return;
              if (hostId) connectRemoteHostShell(hostId, slot.current);
              else connectRemoteShell(id, slot.current);
              setVersion((value) => value + 1);
            }}
          >
            <TerminalWindowIcon aria-hidden="true" />
            {shell ? copy.reconnectShell : copy.openShell}
          </Button>
        )}
      </header>
      {shell?.error && (
        <p role="alert" className="px-3 py-2 text-ui text-destructive">
          {shell.error}
        </p>
      )}
      <div className="min-h-0 flex-1 px-2 pt-2">
        <div className="size-full" ref={slot} />
      </div>
    </section>
  );
}
