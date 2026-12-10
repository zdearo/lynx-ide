import type { RunningCommand } from "@/bindings";
import { DetailSection } from "@/bots/DetailSection";
import { XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

/** The commands the bot left running, each with the end of what it printed and a way to stop it. */
export function CommandsList({
  running,
  onStop,
}: {
  running: RunningCommand[];
  onStop: (session: string) => void;
}) {
  const text = copy.bots.agents.commands;
  return (
    <DetailSection title={text.title}>
      {running.length === 0 ? (
        <p className="text-ui text-muted-foreground">{text.none}</p>
      ) : (
        <ul
          role="list"
          aria-label={text.title}
          className="grid grid-cols-1 gap-1"
        >
          {running.map((one) => (
            <li
              key={one.session}
              className="grid gap-1 rounded-md bg-muted/40 py-1.5 pr-1 pl-2.5"
            >
              <div className="flex min-w-0 items-center gap-2">
                <span
                  aria-hidden="true"
                  className={cn(
                    "size-2 shrink-0 rounded-full",
                    one.running ? "bg-live" : "border border-muted-foreground",
                  )}
                />
                <span className="min-w-0 flex-1 truncate font-mono text-ui">
                  {one.command}
                </span>
                <span className="shrink-0 text-meta text-muted-foreground">
                  {one.running ? text.running : text.ended}
                </span>
                {one.running && (
                  <TooltipIconButton
                    label={text.stop(one.command)}
                    onClick={() => onStop(one.session)}
                  >
                    <XIcon />
                  </TooltipIconButton>
                )}
              </div>
              <details className="pr-1.5">
                <summary className="cursor-pointer text-meta text-muted-foreground">
                  {text.output}
                </summary>
                <pre className="mt-1 max-h-48 overflow-auto font-mono text-meta whitespace-pre-wrap break-all">
                  {one.output || text.noOutput}
                </pre>
              </details>
            </li>
          ))}
        </ul>
      )}
    </DetailSection>
  );
}

/** What the row says about its worker: its agent's status while it runs, or that it ended. */
