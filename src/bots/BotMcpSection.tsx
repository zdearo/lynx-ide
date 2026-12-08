import { useEffect, useState } from "react";
import { PlusIcon, XIcon } from "@/components/icons/line-icons";
import { toast } from "sonner";

import { commands, type BotMcpServer } from "@/bindings";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { DetailRow } from "@/bots/DetailSection";
import { McpServerDialog } from "@/bots/McpServerDialog";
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

/** The MCP servers a bot can call, with a way to add more from a config and to take each one back. */
export function BotMcpSection({ botId }: { botId: string }) {
  const [servers, setServers] = useState<BotMcpServer[] | null>(null);
  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState(false);
  const text = copy.bots.mcp;

  useEffect(() => {
    let current = true;
    unwrap(commands.botsMcpServers(botId))
      .then((found) => {
        if (current) setServers(found);
      })
      .catch((error: unknown) =>
        toast.error(text.loadFailed, { description: errorMessage(error) }),
      );
    return () => {
      current = false;
    };
  }, [botId, text.loadFailed]);

  async function remove(name: string) {
    try {
      setServers(await unwrap(commands.botsMcpRemove(botId, name)));
    } catch (error) {
      toast.error(text.removeFailed, { description: errorMessage(error) });
    }
  }

  return (
    <>
      <BotConfigRow
        label={text.title}
        summary={
          servers === null ? text.loading : text.configured(servers.length)
        }
        onClick={() => setOpen(true)}
      />
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>{text.title}</DialogTitle>
            <DialogDescription>{text.hint}</DialogDescription>
          </DialogHeader>
          {servers === null ? (
            <p className="text-ui text-muted-foreground">{text.loading}</p>
          ) : servers.length === 0 ? (
            <p className="rounded-md border border-dashed border-border px-3 py-6 text-center text-ui text-muted-foreground">
              {text.none}
            </p>
          ) : (
            <ul role="list" aria-label={text.title} className="grid gap-1">
              {servers.map((server) => (
                <DetailRow
                  key={server.name}
                  title={server.name}
                  subtitle={`${text.kind[server.kind]} ${server.target}`}
                  mono
                  action={
                    <TooltipIconButton
                      label={text.removeLabel(server.name)}
                      onClick={() => void remove(server.name)}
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
        <McpServerDialog
          botId={botId}
          onAdded={setServers}
          onClose={() => setAdding(false)}
        />
      )}
    </>
  );
}
