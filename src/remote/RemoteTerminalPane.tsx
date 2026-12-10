import { useEffect, useRef, useState } from "react";
import { TerminalWindowIcon } from "@phosphor-icons/react";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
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

  const connected = shell?.phase === "connected";
  return (
    <section className="relative flex h-full min-h-0 flex-col">
      <div
        aria-hidden={!connected && !shell}
        className={cn(
          "min-h-0 flex-1 px-2 pt-2",
          (!shell || !!pending) && "pointer-events-none",
        )}
      >
        <div className="size-full" ref={slot} />
      </div>
      {!connected && (
        <div className="pointer-events-none absolute inset-0 grid place-items-center px-4">
          <div className="pointer-events-auto flex w-fit max-w-full flex-col items-center gap-3 rounded-lg bg-background/95 p-4 text-center">
            <p
              role={shell?.error && !pending ? "alert" : "status"}
              className={cn(
                "max-w-sm break-words text-ui",
                shell?.error && !pending
                  ? "text-destructive"
                  : "text-muted-foreground",
              )}
            >
              {pending ??
                shell?.error ??
                (shell ? copy.shellEnded : copy.shellIdle)}
            </p>
            <Button
              size="sm"
              disabled={!!pending}
              onClick={() => {
                if (!slot.current) return;
                const open = hostId
                  ? connectRemoteHostShell(hostId, slot.current)
                  : connectRemoteShell(id, slot.current);
                void open.then(() => setVersion((value) => value + 1));
              }}
            >
              <TerminalWindowIcon aria-hidden="true" />
              {copy.openShell}
            </Button>
          </div>
        </div>
      )}
    </section>
  );
}
