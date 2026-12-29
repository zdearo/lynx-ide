import { useEffect } from "react";
import { ArrowRightIcon, PushPinIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import { BotAvatar } from "@/bots/BotAvatar";
import { useBotsStore } from "@/bots/bots-store";
import { MAX_PINNED_BOTS, useHomeBotsStore } from "@/bots/home-bots-store";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useDialogStore } from "@/dialog-store";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { useNavigationStore } from "@/navigation/navigation-store";
import { copy } from "@/ui-copy";

/** The bots kept at hand in Home: picking one puts its chat in the centre. */
export function PinnedBots({ onNavigate }: { onNavigate?: () => void }) {
  const bots = useBotsStore((state) => state.bots);
  const load = useBotsStore((state) => state.load);
  const selectedId = useBotsStore((state) => state.selectedId);
  const pinned = useHomeBotsStore((state) => state.pinned);
  const open = useHomeBotsStore((state) => state.open);
  const askBotWizard = useDialogStore((state) => state.askBotWizard);
  const failed = copy.bots.loadFailed;

  useEffect(() => {
    load().catch((error: unknown) =>
      toast.error(failed, { description: errorMessage(error) }),
    );
  }, [load, failed]);

  // A deleted bot leaves its pin behind, which shows nothing and takes no place.
  const shown = pinned.flatMap(
    (id) => bots?.find((bot) => bot.id === id) ?? [],
  );

  return (
    <section aria-labelledby="pinned-bots" className="px-2 pt-2">
      <div className="flex h-7 items-center pl-1.5">
        <h3 id="pinned-bots" className="flex-1 text-meta text-muted-foreground">
          {copy.bots.title}
        </h3>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <TooltipIconButton size="icon-xs" label={copy.bots.pinned.choose}>
              <PushPinIcon />
            </TooltipIconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="min-w-44">
            {bots?.map((bot) => (
              <DropdownMenuCheckboxItem
                key={bot.id}
                checked={pinned.includes(bot.id)}
                disabled={
                  !pinned.includes(bot.id) && shown.length >= MAX_PINNED_BOTS
                }
                onSelect={(event) => event.preventDefault()}
                onCheckedChange={() => {
                  // Dead pins are dropped first, so they never fill the limit.
                  const home = useHomeBotsStore.getState();
                  for (const id of home.pinned)
                    if (!bots.some((b) => b.id === id)) home.toggle(id);
                  useHomeBotsStore.getState().toggle(bot.id);
                }}
              >
                <BotAvatar
                  name={bot.name}
                  seed={bot.id}
                  color={bot.color}
                  size="xs"
                />
                {bot.name}
              </DropdownMenuCheckboxItem>
            ))}
            {bots && bots.length > 0 && <DropdownMenuSeparator />}
            <DropdownMenuItem onSelect={() => askBotWizard(true)}>
              {copy.bots.newBot}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <TooltipIconButton
          size="icon-xs"
          label={copy.bots.pinned.openAll}
          onClick={() => useNavigationStore.getState().selectView("bots", true)}
        >
          <ArrowRightIcon />
        </TooltipIconButton>
      </div>
      {shown.length === 0 ? (
        <p className="px-1.5 text-meta text-muted-foreground">
          {copy.bots.pinned.none}
        </p>
      ) : (
        <ul className="mt-1 grid grid-cols-3 gap-1.5">
          {shown.map((bot) => {
            const current = open && bot.id === selectedId;
            return (
              <li key={bot.id} className="min-w-0">
                <button
                  type="button"
                  aria-current={current ? "true" : undefined}
                  title={bot.name}
                  onClick={() => {
                    useHomeBotsStore.getState().show(bot.id);
                    onNavigate?.();
                  }}
                  className={cn(
                    "flex w-full flex-col items-center gap-1 rounded-lg px-1 py-2 outline-none focus-visible:ring-2 focus-visible:ring-ring",
                    current ? "bg-muted" : "bg-muted/40 hover:bg-muted/70",
                  )}
                >
                  <BotAvatar
                    name={bot.name}
                    seed={bot.id}
                    color={bot.color}
                    size="lg"
                  />
                  <span className="w-full truncate text-center text-meta">
                    {bot.name}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
