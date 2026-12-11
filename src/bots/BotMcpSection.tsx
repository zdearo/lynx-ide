import { useEffect, useRef, useState } from "react";
import {
  CaretRightIcon,
  GlobeSimpleIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";
import { PlusIcon, XIcon } from "@/components/icons/line-icons";
import { toast } from "sonner";

import { commands, type BotMcpServer } from "@/bindings";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { McpRulesSection } from "@/bots/mcp-approval/McpRulesSection";
import { McpServerDialog } from "@/bots/McpServerDialog";
import { botToolsIpc, type McpProbe } from "@/bots/tools/bot-tools-ipc";
import { ToolShelf, ToolShelfRow } from "@/bots/tools/ToolShelf";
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
}: {
  botId: string;
  inline?: boolean;
}) {
  // A different bot never inherits connection results from this one.
  return <Connections key={botId} botId={botId} inline={inline} />;
}

function serverTools(probe: McpProbe | undefined) {
  return probe?.status === "connected" ? probe.tools : undefined;
}

function Connections({ botId, inline }: { botId: string; inline: boolean }) {
  const [servers, setServers] = useState<BotMcpServer[] | null>(null);
  const [loadError, setLoadError] = useState(false);
  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState(false);
  const [results, setResults] = useState<Record<string, McpProbe | undefined>>(
    {},
  );
  const [pending, setPending] = useState<string | null>(null);
  const [selected, setSelected] = useState<BotMcpServer | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const detailTrigger = useRef<HTMLButtonElement>(null);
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
  }

  async function remove(name: string) {
    if (pending) return;
    setPending(name);
    try {
      changed(await unwrap(commands.botsMcpRemove(botId, name)));
      setSelected(null);
      setConfirmRemove(false);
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
      variant="default"
      disabled={pending !== null}
      onClick={() => setAdding(true)}
    >
      <PlusIcon />
      {text.add}
    </Button>
  );
  function testActions(server: BotMcpServer) {
    const result = results[server.name];
    return (
      <>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            disabled={pending !== null}
            aria-label={text.testLabel(server.name)}
            title={server.kind === "command" ? text.commandTestHint : undefined}
            onClick={() => void probe(server.name)}
          >
            {pending === server.name ? text.testing : text.test}
          </Button>
          <span
            aria-live="polite"
            className="min-w-0 break-words text-meta text-muted-foreground"
          >
            {result?.status === "connected"
              ? text.connected(result.tools.length)
              : result?.status === "failed"
                ? result.message
                : text.notTested}
          </span>
        </div>
        {result?.status === "connected" && result.tools.length > 0 && (
          <details className="group/tool-list border-t border-border/60 pt-2 text-meta text-muted-foreground">
            <summary className="flex cursor-pointer list-none items-center gap-1.5 rounded-sm focus-visible:outline-2 focus-visible:outline-ring [&::-webkit-details-marker]:hidden">
              <CaretRightIcon
                aria-hidden="true"
                className="size-3 group-open/tool-list:rotate-90"
              />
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
      </>
    );
  }

  const list =
    loadError || servers === null || servers.length === 0 ? (
      <p
        role={loadError ? "alert" : "status"}
        className={
          inline
            ? "rounded-md bg-card/50 px-3 py-2 text-nested text-muted-foreground"
            : "text-ui text-muted-foreground"
        }
      >
        {loadError
          ? text.loadFailed
          : servers === null
            ? text.loading
            : text.none}
      </p>
    ) : inline ? (
      <ul
        aria-label={text.title}
        className="grid min-w-0 divide-y divide-sidebar-border overflow-hidden rounded-md border border-sidebar-border bg-card/50"
      >
        {servers.map((server) => (
          <ToolShelfRow
            key={server.name}
            icon={
              server.kind === "command" ? (
                <TerminalWindowIcon />
              ) : (
                <GlobeSimpleIcon />
              )
            }
            label={server.name}
            info={
              results[server.name]?.status === "connected"
                ? text.tested
                : results[server.name]?.status === "failed"
                  ? text.needsAttention
                  : text.transportLabel[server.kind]
            }
            onOpen={(button) => {
              detailTrigger.current = button;
              setConfirmRemove(false);
              setSelected(server);
            }}
          />
        ))}
      </ul>
    ) : (
      <ul aria-label={text.title} className="grid min-w-0 gap-1.5">
        {servers.map((server) => (
          <li
            key={server.name}
            className="grid min-w-0 gap-2 rounded-md border border-border bg-muted/25 px-2.5 py-2"
          >
            <div className="flex min-w-0 justify-between gap-2">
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
            {testActions(server)}
          </li>
        ))}
      </ul>
    );

  return (
    <>
      {inline ? (
        <ToolShelf
          title={text.title}
          add={text.add}
          count={servers?.length}
          disabled={pending !== null}
          onAdd={() => setAdding(true)}
        >
          {list}
        </ToolShelf>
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
      {selected && (
        <Dialog open onOpenChange={(value) => !value && setSelected(null)}>
          <DialogContent
            className="max-h-[90dvh] overflow-y-auto sm:max-w-md"
            onCloseAutoFocus={(event) => {
              if (detailTrigger.current?.isConnected) {
                event.preventDefault();
                detailTrigger.current.focus();
              }
            }}
          >
            <DialogHeader>
              <DialogTitle>{selected.name}</DialogTitle>
              <DialogDescription>
                {selected.kind === "command"
                  ? text.detailCommandHint
                  : text.detailHint}
              </DialogDescription>
            </DialogHeader>
            <p className="break-all rounded-md bg-muted/40 p-2.5 font-mono text-meta text-muted-foreground">
              {selected.target}
            </p>
            {testActions(selected)}
            <McpRulesSection
              key={`${botId}:${selected.name}`}
              botId={botId}
              server={selected.name}
              discoveredTools={serverTools(results[selected.name])}
            />
            <DialogFooter>
              {confirmRemove ? (
                <>
                  <p
                    role="status"
                    className="flex-1 text-meta text-muted-foreground"
                  >
                    {text.removeHint(selected.name)}
                  </p>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={pending !== null}
                    onClick={() => setConfirmRemove(false)}
                  >
                    {text.dialog.cancel}
                  </Button>
                  <Button
                    variant="destructive"
                    size="sm"
                    disabled={pending !== null}
                    onClick={() => void remove(selected.name)}
                  >
                    {text.remove}
                  </Button>
                </>
              ) : (
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={pending !== null}
                  onClick={() => setConfirmRemove(true)}
                >
                  {text.remove}
                </Button>
              )}
            </DialogFooter>
          </DialogContent>
        </Dialog>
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
