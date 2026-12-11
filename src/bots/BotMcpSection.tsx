import { useEffect, useState } from "react";
import { PlusIcon, XIcon } from "@/components/icons/line-icons";
import { toast } from "sonner";

import { commands, type BotMcpServer } from "@/bindings";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { DetailSection } from "@/bots/DetailSection";
import { McpServerDialog } from "@/bots/McpServerDialog";
import { botToolsIpc, type McpProbe } from "@/bots/tools/bot-tools-ipc";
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

export function BotMcpSection({
  botId,
  inline = false,
  onChanged,
}: {
  botId: string;
  inline?: boolean;
  onChanged?: () => void;
}) {
  // A different bot never inherits connection results from this one.
  return (
    <Connections
      key={botId}
      botId={botId}
      inline={inline}
      onChanged={onChanged}
    />
  );
}

function Connections({
  botId,
  inline,
  onChanged,
}: {
  botId: string;
  inline: boolean;
  onChanged?: () => void;
}) {
  const [servers, setServers] = useState<BotMcpServer[] | null>(null);
  const [loadError, setLoadError] = useState(false);
  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState(false);
  const [results, setResults] = useState<Record<string, McpProbe | undefined>>(
    {},
  );
  const [pending, setPending] = useState<string | null>(null);
  const text = copy.bots.mcp;

  useEffect(() => {
    let current = true;
    unwrap(commands.botsMcpServers(botId))
      .then((found) => {
        if (current) setServers(found);
      })
      .catch((error: unknown) => {
        if (!current) return;
        setLoadError(true);
        toast.error(text.loadFailed, { description: errorMessage(error) });
      });
    return () => {
      current = false;
    };
  }, [botId, text.loadFailed]);

  function changed(found: BotMcpServer[]) {
    setServers(found);
    setLoadError(false);
    setResults({});
    onChanged?.();
  }

  async function remove(name: string) {
    if (pending) return;
    setPending(name);
    try {
      changed(await unwrap(commands.botsMcpRemove(botId, name)));
    } catch (error) {
      toast.error(text.removeFailed, { description: errorMessage(error) });
    } finally {
      setPending(null);
    }
  }

  async function probe(name: string) {
    if (pending) return;
    setPending(name);
    try {
      const result = await botToolsIpc.mcpProbe(botId, name);
      setResults((previous) => ({ ...previous, [name]: result }));
    } catch {
      setResults((previous) => ({
        ...previous,
        [name]: { status: "failed", message: text.testFailed },
      }));
    } finally {
      setPending(null);
    }
  }

  const addButton = (
    <Button
      variant={inline ? "outline" : "default"}
      size={inline ? "xs" : "default"}
      disabled={pending !== null}
      onClick={() => setAdding(true)}
    >
      <PlusIcon />
      {text.add}
    </Button>
  );
  const list = loadError ? (
    <p role="alert" className="text-ui text-destructive">
      {text.loadFailed}
    </p>
  ) : servers === null ? (
    <p className="text-ui text-muted-foreground">{text.loading}</p>
  ) : servers.length === 0 ? (
    <p className="rounded-md border border-dashed border-border px-3 py-4 text-center text-nested text-muted-foreground">
      {text.none}
    </p>
  ) : (
    <ul aria-label={text.title} className="grid min-w-0 gap-1.5">
      {servers.map((server) => {
        const result = results[server.name];
        return (
          <li
            key={server.name}
            className="grid min-w-0 gap-2 rounded-md border border-border bg-muted/25 px-2.5 py-2"
          >
            <div className="flex items-start justify-between gap-2">
              <div className="min-w-0">
                <p className="truncate text-ui font-medium">{server.name}</p>
                <p className="truncate font-mono text-meta text-muted-foreground">
                  {text.kind[server.kind]} {server.target}
                </p>
              </div>
              <TooltipIconButton
                label={text.removeLabel(server.name)}
                disabled={pending !== null}
                onClick={() => void remove(server.name)}
              >
                <XIcon />
              </TooltipIconButton>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="outline"
                size="xs"
                disabled={pending !== null}
                aria-label={text.testLabel(server.name)}
                title={
                  server.kind === "command" ? text.commandTestHint : undefined
                }
                onClick={() => void probe(server.name)}
              >
                {pending === server.name ? text.testing : text.test}
              </Button>
              <span
                aria-live="polite"
                className="min-w-0 flex-1 break-words text-meta text-muted-foreground"
              >
                {result?.status === "connected"
                  ? text.connected(result.tools.length)
                  : result?.status === "failed"
                    ? result.message
                    : text.notTested}
              </span>
            </div>
            {result?.status === "connected" && result.tools.length > 0 && (
              <details className="border-t border-border/60 pt-1.5 text-meta text-muted-foreground">
                <summary className="cursor-pointer rounded-sm focus-visible:outline-2 focus-visible:outline-ring">
                  {text.tools}
                </summary>
                <ul className="mt-1.5 grid gap-0.5 font-mono">
                  {result.tools.map((tool) => (
                    <li key={tool} className="break-all">
                      {tool}
                    </li>
                  ))}
                </ul>
              </details>
            )}
          </li>
        );
      })}
    </ul>
  );

  return (
    <>
      {inline ? (
        <DetailSection title={text.title} hint={text.hint} actions={addButton}>
          {list}
        </DetailSection>
      ) : (
        <>
          <BotConfigRow
            label={text.title}
            summary={
              servers === null ? text.loading : text.configured(servers.length)
            }
            onClick={() => setOpen(true)}
          />
          <Dialog open={open} onOpenChange={setOpen}>
            <DialogContent className="max-h-[90dvh] overflow-y-auto sm:max-w-lg">
              <DialogHeader>
                <DialogTitle>{text.title}</DialogTitle>
                <DialogDescription>{text.hint}</DialogDescription>
              </DialogHeader>
              {list}
              <DialogFooter>
                <Button variant="outline" onClick={() => setOpen(false)}>
                  {text.close}
                </Button>
                {addButton}
              </DialogFooter>
            </DialogContent>
          </Dialog>
        </>
      )}
      {adding && (
        <McpServerDialog
          botId={botId}
          onAdded={changed}
          onClose={() => setAdding(false)}
        />
      )}
    </>
  );
}
