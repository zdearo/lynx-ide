import { useEffect, useRef, useState } from "react";
import { TerminalWindowIcon } from "@phosphor-icons/react";

import { Button } from "@/components/ui/button";
import {
  attachRemoteShell,
  connectRemoteShell,
  disconnectRemoteShell,
  useRemoteShells,
} from "@/remote/remote-terminal";
import { remoteCopy as copy } from "@/ui-copy/remote";

export function RemoteTerminalPane({ checkoutId }: { checkoutId: string }) {
  const slot = useRef<HTMLDivElement>(null);
  const shell = useRemoteShells((s) => s.status[checkoutId]);
  const [version, setVersion] = useState(0);

  useEffect(() => {
    if (slot.current) return attachRemoteShell(checkoutId, slot.current);
  }, [checkoutId, version]);

  return (
    <section className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-hairline bg-sidebar px-3 py-2">
        <span role="status" className="text-meta text-muted-foreground">
          {shell ? copy.shellPhase[shell.phase] : copy.shellHint}
        </span>
        {shell?.mayDisconnect ? (
          <Button
            variant="outline"
            size="sm"
            onClick={() => void disconnectRemoteShell(checkoutId)}
          >
            {copy.closeShell}
          </Button>
        ) : (
          <Button
            size="sm"
            disabled={shell?.phase === "stopping"}
            onClick={() => {
              if (!slot.current) return;
              connectRemoteShell(checkoutId, slot.current);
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
