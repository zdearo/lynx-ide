import type { BotSummary } from "@/bindings";
import { cn } from "@/lib/utils";

/** The machine of a bot's id: empty for this computer. */
const machineOf = (id: string) => id.split("@")[1] ?? "";

/** The bots of a channel, as toggle chips: the ones picked are its members. */
export function MemberPicker({
  bots,
  value,
  onChange,
  machine,
}: {
  bots: BotSummary[];
  value: string[];
  onChange: (members: string[]) => void;
  /** Set on a channel that exists, which stays on the machine that keeps it. */
  machine?: string;
}) {
  // A channel's bots all live on one machine.
  const only = machine ?? (value.length ? machineOf(value[0]) : undefined);
  function toggle(id: string) {
    onChange(
      value.includes(id)
        ? value.filter((member) => member !== id)
        : [...value, id],
    );
  }

  return (
    <div className="flex flex-wrap gap-1.5">
      {bots
        .filter((bot) => machine === undefined || machineOf(bot.id) === machine)
        .map((bot) => {
          const picked = value.includes(bot.id);
          return (
            <button
              key={bot.id}
              type="button"
              aria-pressed={picked}
              disabled={only !== undefined && machineOf(bot.id) !== only}
              onClick={() => toggle(bot.id)}
              className={cn(
                "rounded-md px-2.5 py-1 text-meta outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-40",
                picked
                  ? "bg-accent text-foreground"
                  : "bg-muted/40 text-muted-foreground",
              )}
            >
              {bot.name}
              {/* A host's bot shows its machine where a local one shows its team. */}
              {machineOf(bot.id) && ` · ${bot.team ?? ""}`}
            </button>
          );
        })}
    </div>
  );
}
