import { useEffect, useState } from "react";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { CommandPatternsDialog } from "@/bots/CommandPatternsDialog";
import { DetailRow } from "@/bots/DetailSection";
import { PlusIcon, XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/** The command patterns a bot may run, with a way to add some and to take each one back. */
export function BotCommandsSection({ botId }: { botId: string }) {
  const [patterns, setPatterns] = useState<string[] | null>(null);
  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState(false);
  const text = copy.bots.commands;

  useEffect(() => {
    let current = true;
    unwrap(commands.botsAllowedCommands(botId))
      .then((found) => {
        if (current) setPatterns(found);
      })
      .catch((error: unknown) =>
        toast.error(text.loadFailed, { description: errorMessage(error) }),
      );
    return () => {
      current = false;
    };
  }, [botId, text.loadFailed]);

  async function remove(pattern: string) {
    try {
      setPatterns(await unwrap(commands.botsDisallowCommand(botId, pattern)));
    } catch (error) {
      toast.error(text.removeFailed, { description: errorMessage(error) });
    }
  }

  return (
    <>
      <BotConfigRow
        label={text.title}
        summary={
          patterns === null ? text.loading : text.assigned(patterns.length)
        }
        onClick={() => setOpen(true)}
      />
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>{text.title}</DialogTitle>
            <DialogDescription>{text.hint}</DialogDescription>
          </DialogHeader>
          {patterns === null ? (
            <p className="text-ui text-muted-foreground">{text.loading}</p>
          ) : patterns.length === 0 ? (
            <p className="rounded-md border border-dashed border-border px-3 py-6 text-center text-ui text-muted-foreground">
              {text.none}
            </p>
          ) : (
            <ul role="list" aria-label={text.title} className="grid gap-1">
              {patterns.map((pattern) => (
                <DetailRow
                  key={pattern}
                  title={pattern}
                  mono
                  action={
                    <TooltipIconButton
                      label={text.removeLabel(pattern)}
                      onClick={() => void remove(pattern)}
                    >
                      <XIcon />
                    </TooltipIconButton>
                  }
                />
              ))}
            </ul>
          )}
          <DialogFooter>
            <Button variant="outline" onClick={() => setOpen(false)}>
              {text.close}
            </Button>
            <Button onClick={() => setAdding(true)}>
              <PlusIcon />
              {text.add}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      {adding && (
        <CommandPatternsDialog
          botId={botId}
          onAdded={setPatterns}
          onClose={() => setAdding(false)}
        />
      )}
    </>
  );
}
