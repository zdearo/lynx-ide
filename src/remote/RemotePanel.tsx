import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { AddMachineDialog } from "@/remote/AddMachineDialog";
import { useHostChats } from "@/remote/host-chats";
import { useRemoteStore } from "@/remote/remote-ipc";
import { SidebarEntityIcon } from "@/sidebar-icons/SidebarEntityIcon";
import { machineCopy } from "@/ui-copy/machines";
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
          phase === "connected" && "border-live bg-live",
          phase === "unsupported" && "border-destructive bg-destructive",
          (phase === "connecting" || phase === "reconnecting") &&
            "motion-safe:animate-pulse",
        )}
      />
      {copy.hostPhase[phase]}
    </span>
  );
}

export function RemotePanel({ onNavigate }: { onNavigate?: () => void }) {
  const hosts = useRemoteStore((s) => s.hosts);
  const selected = useRemoteStore((s) => s.hostId);

  return (
    <section className="flex h-full min-h-0 flex-col bg-sidebar">
      <header className="flex min-h-12 shrink-0 items-center justify-between gap-2 px-3">
        <h2 className="text-ui font-semibold">{copy.hosts}</h2>
        <AddMachineDialog compact />
      </header>
      <ul className="min-h-0 space-y-1 overflow-y-auto px-2 pb-3">
        {hosts.map((host) => (
          <li key={host.id}>
            <Button
              variant="ghost"
              aria-current={selected === host.id}
              className={cn(
                "h-auto min-h-10 w-full justify-start gap-2 px-2 py-1.5 font-normal",
                selected === host.id && "bg-card",
              )}
              onClick={() => {
                useRemoteStore.getState().selectHost(host.id);
                onNavigate?.();
              }}
            >
              <SidebarEntityIcon kind="host" id={host.id} />
              <span className="grid min-w-0 flex-1 text-left">
                <span
                  title={host.label}
                  className="truncate text-ui font-medium"
                >
                  {host.label}
                </span>
                <HostCounts hostId={host.id} />
              </span>
              <HostStatus phase={host.status ?? "offline"} />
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

/** What the host has at work and waiting, from its conversations; nothing when there is none. */
function HostCounts({ hostId }: { hostId: string }) {
  const chats = useHostChats(hostId);
  const waiting = chats.filter((chat) => chat.waiting).length;
  const text = machineCopy.counts(chats.length - waiting, waiting);
  return (
    text && (
      <span className="truncate text-meta text-muted-foreground">{text}</span>
    )
  );
}
