import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { AddHostDialog } from "@/remote/RemoteForms";
import { useRemoteStore } from "@/remote/remote-ipc";
import { SidebarEntityIcon } from "@/sidebar-icons/SidebarEntityIcon";
import { remoteCopy as copy } from "@/ui-copy/remote";

type HostPhase = keyof typeof copy.hostPhase;

export function HostStatus({ phase }: { phase: HostPhase }) {
  return (
    <span
      role="status"
      title={copy.hostCheck}
      className="inline-flex shrink-0 items-center gap-1.5 text-meta font-normal text-muted-foreground"
    >
      <span
        aria-hidden="true"
        className={cn(
          "size-1.5 rounded-full border border-current",
          phase === "reachable" && "border-live bg-live",
          phase === "offline" && "border-destructive bg-destructive",
          phase === "checking" && "motion-safe:animate-pulse",
        )}
      />
      {copy.hostPhase[phase]}
    </span>
  );
}

export function RemotePanel({ onNavigate }: { onNavigate?: () => void }) {
  const hosts = useRemoteStore((s) => s.hosts);
  const selected = useRemoteStore((s) => s.hostId);
  const probes = useRemoteStore((s) => s.probes);

  return (
    <section className="flex h-full min-h-0 flex-col bg-sidebar">
      <header className="flex min-h-11 shrink-0 items-center justify-between gap-2 px-3">
        <h2 className="text-ui font-semibold">{copy.hosts}</h2>
        <AddHostDialog compact />
      </header>
      <ul className="min-h-0 space-y-1 overflow-y-auto px-2 pb-3">
        {hosts.map((host) => (
          <li key={host.id}>
            <Button
              variant="ghost"
              aria-current={selected === host.id}
              className={cn(
                "h-auto min-h-10 w-full justify-start gap-2 px-2 py-1.5 font-normal",
                selected === host.id && "border-hairline bg-card",
              )}
              onClick={() => {
                useRemoteStore.getState().selectHost(host.id);
                onNavigate?.();
              }}
            >
              <SidebarEntityIcon kind="host" id={host.id} />
              <span
                title={host.label}
                className="min-w-0 flex-1 truncate text-left text-ui font-medium"
              >
                {host.label}
              </span>
              <HostStatus phase={probes[host.id]?.phase ?? "unknown"} />
            </Button>
          </li>
        ))}
      </ul>
      {hosts.length === 0 && (
        <p className="px-3 pb-3 text-meta text-muted-foreground">
          {copy.noHosts}
        </p>
      )}
    </section>
  );
}
