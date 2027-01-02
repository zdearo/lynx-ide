import { useEffect, useState } from "react";

import { cn } from "@/lib/utils";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import type { ConnectionStatus } from "@/bindings";
import { remoteCopy as copy } from "@/ui-copy/remote";
import { botHostId, isSshWorktreeKey } from "@/remote/worktree-key";

const POLL_MS = 3000;
/** A blink of the network is not worth a warning. */
const WARN_AFTER_MS = 2000;

/** Machines already reached for, for as long as the app runs. */
const probed = new Set<string>();

export function HostDot({ phase }: { phase: ConnectionStatus }) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        "size-1.5 shrink-0 rounded-full border border-current",
        phase === "connected" && "border-live bg-live",
        phase === "unsupported" && "border-destructive bg-destructive",
        (phase === "connecting" || phase === "reconnecting") &&
          "motion-safe:animate-pulse",
      )}
    />
  );
}

/** The machine of a worktree; nothing for one of this computer. */
export function WorktreeMachine({ path }: { path: string }) {
  const destination = useWorkspaceStore((state) =>
    isSshWorktreeKey(path)
      ? Object.values(state.worktrees)
          .flat()
          .find((entry) => entry?.path === path)?.destination
      : undefined,
  );
  return destination ? <MachineBadge {...destination} /> : null;
}

export function BotMachine({ bot }: { bot: string }) {
  const hostId = botHostId(bot);
  const label = useRemoteStore(
    (state) => state.hosts.find((host) => host.id === hostId)?.label,
  );
  return hostId && label ? (
    <MachineBadge hostId={hostId} label={label} />
  ) : null;
}

/** Connects to the machines on screen and keeps their state fresh. */
export function useWatchMachines(hostIds: string[]) {
  const wanted = [...new Set(hostIds)].sort().join(" ");
  useEffect(() => {
    if (!wanted) return;
    let current = true;
    let timer: number | undefined;
    const tick = async () => {
      await useRemoteStore.getState().refreshHostStatus();
      if (current) timer = window.setTimeout(tick, POLL_MS);
    };
    void (async () => {
      if (!useRemoteStore.getState().hostList)
        await useRemoteStore.getState().load();
      if (!current) return;
      for (const id of wanted.split(" ")) {
        const host = useRemoteStore.getState().hosts.find((h) => h.id === id);
        if (!host || host.status === "connected" || probed.has(id)) continue;
        probed.add(id);
        void useRemoteStore.getState().probe(id);
      }
      void tick();
    })();
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [wanted]);
}

/** The machine a project lives on and how it is; "Reconnecting" only after 2 s. */
export function MachineBadge({
  id,
  hostId,
  label,
}: {
  id?: string;
  hostId: string;
  label: string;
}) {
  const host = useRemoteStore((s) => s.hosts.find((h) => h.id === hostId));
  const status = host?.status ?? "offline";
  const connected = status === "connected";
  const [late, setLate] = useState(false);

  useEffect(() => {
    if (connected) return;
    const timer = window.setTimeout(() => setLate(true), WARN_AFTER_MS);
    return () => {
      window.clearTimeout(timer);
      setLate(false);
    };
  }, [connected]);

  const phase = status === "reconnecting" && !late ? "connected" : status;
  const name = host?.label ?? label;
  return (
    <span
      id={id}
      title={`${name} · ${copy.hostPhase[phase]}`}
      className="inline-flex max-w-1/2 min-w-0 items-center gap-1 rounded-sm bg-muted px-1.5 text-meta font-normal text-muted-foreground"
    >
      <HostDot phase={phase} />
      <span className="truncate">{name}</span>
      <span className={cn("shrink-0", phase === "connected" && "sr-only")}>
        {copy.hostPhase[phase]}
      </span>
    </span>
  );
}
