import { useEffect, useState } from "react";
import { toast } from "sonner";

import { commands, type Grant } from "@/bindings";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { DetailRow } from "@/bots/DetailSection";
import { XIcon } from "@/components/icons/line-icons";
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

/** The projects a bot may read and orchestrate, with a way to revoke each grant. */
export function BotAccess({ botId }: { botId: string }) {
  const [grants, setGrants] = useState<Grant[] | null>(null);
  const [open, setOpen] = useState(false);
  // What a host's bot was let into on this computer.
  const [here, setHere] = useState<Grant[]>([]);
  const text = copy.bots.access;

  useEffect(() => {
    let current = true;
    unwrap(commands.botsGrants(botId))
      .then((found) => {
        if (current) setGrants(found);
      })
      .catch((error: unknown) =>
        toast.error(text.revokeFailed, { description: errorMessage(error) }),
      );
    unwrap(commands.botsDesktopGrants(botId))
      .then((found) => {
        if (current) setHere(found);
      })
      .catch((error: unknown) =>
        toast.error(text.revokeFailed, { description: errorMessage(error) }),
      );
    return () => {
      current = false;
    };
  }, [botId, text.revokeFailed]);

  async function revokeHere(repoId: string) {
    try {
      setHere(await unwrap(commands.botsRevokeDesktopAccess(botId, repoId)));
    } catch (error) {
      toast.error(text.revokeFailed, { description: errorMessage(error) });
    }
  }

  async function revoke(repoId: string) {
    try {
      setGrants(await unwrap(commands.botsRevokeAccess(botId, repoId)));
    } catch (error) {
      toast.error(text.revokeFailed, { description: errorMessage(error) });
    }
  }

  return (
    <>
      <BotConfigRow
        label={text.projects}
        summary={
          grants === null
            ? text.loading
            : text.accessCount(grants.length + here.length)
        }
        onClick={() => setOpen(true)}
      />
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>{text.projects}</DialogTitle>
            <DialogDescription>{text.projectHint}</DialogDescription>
          </DialogHeader>
          {grants === null ? (
            <p className="text-ui text-muted-foreground">{text.loading}</p>
          ) : grants.length === 0 ? (
            <p className="rounded-md border border-dashed border-border px-3 py-6 text-center text-ui text-muted-foreground">
              {text.none}
            </p>
          ) : (
            <ul role="list" aria-label={text.projects} className="grid gap-1">
              {grants.map((grant) => (
                <DetailRow
                  key={grant.id}
                  title={grant.name}
                  action={
                    <TooltipIconButton
                      label={text.revokeLabel(grant.name)}
                      onClick={() => void revoke(grant.id)}
                    >
                      <XIcon />
                    </TooltipIconButton>
                  }
                />
              ))}
            </ul>
          )}
          {here.length > 0 && (
            <>
              <h3 className="text-ui font-medium">{text.desktopProjects}</h3>
              <ul
                role="list"
                aria-label={text.desktopProjects}
                className="grid gap-1"
              >
                {here.map((grant) => (
                  <DetailRow
                    key={grant.id}
                    title={grant.name}
                    action={
                      <TooltipIconButton
                        label={text.revokeLabel(grant.name)}
                        onClick={() => void revokeHere(grant.id)}
                      >
                        <XIcon />
                      </TooltipIconButton>
                    }
                  />
                ))}
              </ul>
            </>
          )}
          <DialogFooter>
            <Button variant="outline" onClick={() => setOpen(false)}>
              {text.close}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
