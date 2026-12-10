import { useEffect, useRef, useState } from "react";
import { TerminalWindowIcon } from "@phosphor-icons/react";

import { Button } from "@/components/ui/button";
import {
  attachRemoteShell,
  connectRemoteHostShell,
  connectRemoteShell,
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
  const pending =
    shell?.phase === "connecting" || shell?.phase === "stopping"
      ? copy.shellPhase[shell.phase]
      : null;

  useEffect(() => {
    if (slot.current) return attachRemoteShell(id, slot.current);
  }, [id, version]);

  return (
    <section className="flex h-full min-h-0 flex-col">
      {shell?.phase !== "connected" && (
        <div className="flex shrink-0 justify-end px-3 py-2">
          {pending ? (
            <span role="status" className="text-meta text-muted-foreground">
              {pending}
            </span>
          ) : (
            <Button
              size="sm"
              onClick={() => {
                if (!slot.current) return;
                const open = hostId
                  ? connectRemoteHostShell(hostId, slot.current)
                  : connectRemoteShell(id, slot.current);
                void open.then(() => setVersion((value) => value + 1));
              }}
            >
              <TerminalWindowIcon aria-hidden="true" />
              {shell ? copy.reconnectShell : copy.openShell}
            </Button>
          )}
        </div>
      )}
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
