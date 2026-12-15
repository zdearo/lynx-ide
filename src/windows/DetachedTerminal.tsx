import { TerminalView } from "@/terminal/TerminalView";
import { useTerminalStore } from "@/terminal/terminal-store";

/** A terminal claimed by a secondary window: the same live session, mounted only by its owner. */
export function DetachedTerminal({ sessionId }: { sessionId: string }) {
  const exists = useTerminalStore((state) =>
    state.sessions.some((session) => session.id === sessionId),
  );
  if (!exists) {
    return <div className="size-full bg-background" aria-busy="true" />;
  }
  return (
    <div className="flex size-full min-h-0 min-w-0 flex-col bg-background">
      <TerminalView terminalId={sessionId} active focused inView />
    </div>
  );
}
