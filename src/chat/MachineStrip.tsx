import { useEffect, useState } from "react";
import { XIcon } from "@/components/icons/line-icons";

import { commands } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/error-message";
import { hostOfWorktree } from "@/remote/machine-connection";
import { MachineProblem } from "@/remote/MachineProblem";
import { useRemoteStore } from "@/remote/remote-ipc";
import { unwrapRemote } from "@/remote/remote-result";
import { openWorktreePreview } from "@/remote/worktree-preview";
import { machineCopy as copy } from "@/ui-copy/machines";

const POLL_MS = 3000;
/** A blink of the network is not worth a warning. */
const WARN_AFTER_MS = 2000;

/** Ports the person already answered about, for as long as the app runs. */
const offered = new Set<string>();

/** Above the composer of a chat on a machine: that it is out of reach, or that a port opened. */
export function MachineStrip({ worktree }: { worktree: string }) {
  const [hostId, setHostId] = useState<string>();
  const host = useRemoteStore((s) =>
    s.hosts.find((item) => item.id === hostId),
  );
  const connected = host?.status === "connected";
  const [late, setLate] = useState(false);
  const [port, setPort] = useState<number>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    let current = true;
    let timer: number | undefined;
    const tick = async () => {
      await useRemoteStore.getState().refreshHostStatus();
      if (current) timer = window.setTimeout(tick, POLL_MS);
    };
    void hostOfWorktree(worktree).then((found) => {
      if (!current || !found) return;
      setHostId(found.id);
      // Nothing may have reached for this machine yet since the app opened.
      if (found.status !== "connected")
        void useRemoteStore.getState().probe(found.id);
      void tick();
    });
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [worktree]);

  useEffect(() => {
    if (!hostId || connected) return;
    const timer = window.setTimeout(() => setLate(true), WARN_AFTER_MS);
    return () => {
      window.clearTimeout(timer);
      setLate(false);
    };
  }, [hostId, connected]);

  useEffect(() => {
    if (!connected) return;
    let current = true;
    let timer: number | undefined;
    const read = async () => {
      const found = await unwrapRemote(
        commands.remoteWorktreePorts(worktree),
      ).catch(() => []);
      if (!current) return;
      setPort(found.find((entry) => !offered.has(`${worktree}:${entry}`)));
      timer = window.setTimeout(read, POLL_MS);
    };
    void read();
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [worktree, connected]);

  if (!host) return null;
  const answered = () => {
    offered.add(`${worktree}:${port}`);
    setPort(undefined);
  };
  return (
    <div className="mx-auto grid w-full max-w-4xl gap-1 px-4">
      {!connected && late && (
        <MachineProblem
          alias={host.alias}
          status={host.status ?? "offline"}
          message={copy.offlineBanner(
            host.label,
            host.status === "reconnecting" || host.status === "connecting",
          )}
          detail={host.connectionDetail}
        >
          <Button
            size="xs"
            variant="outline"
            onClick={() => void useRemoteStore.getState().probe(host.id)}
          >
            {copy.reconnect}
          </Button>
        </MachineProblem>
      )}
      {connected && port !== undefined && (
        <div
          role="status"
          className="flex h-7 items-center gap-2 rounded-md bg-muted/40 pr-1 pl-3 text-nested"
        >
          <span className="min-w-0 flex-1 truncate">{copy.portOpen(port)}</span>
          <Button
            size="xs"
            variant="outline"
            onClick={() =>
              void openWorktreePreview(worktree, port).then(
                answered,
                (failure: unknown) => setError(errorMessage(failure)),
              )
            }
          >
            {copy.openPreview}
          </Button>
          <TooltipIconButton
            size="icon-xs"
            label={copy.dismiss}
            onClick={answered}
          >
            <XIcon />
          </TooltipIconButton>
        </div>
      )}
      {error && (
        <p role="alert" className="text-meta break-words text-destructive">
          {error}
        </p>
      )}
    </div>
  );
}
