import { useState } from "react";

import type { BotMcpServer } from "@/bindings";
import { botToolsIpc, type McpReview } from "@/bots/tools/bot-tools-ipc";
import { mcpConfigOf } from "@/bots/tools/mcp-connection-form";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";

type Transport = "http" | "stdio" | "json";

export function McpServerDialog({
  botId,
  onAdded,
  onClose,
}: {
  botId: string;
  onAdded: (servers: BotMcpServer[]) => void;
  onClose: () => void;
}) {
  const [transport, setTransport] = useState<Transport>("http");
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [executable, setExecutable] = useState("");
  const [args, setArgs] = useState("");
  const [json, setJson] = useState("");
  const [review, setReview] = useState<{
    config: string;
    view: McpReview;
  } | null>(null);
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const text = copy.bots.mcp.dialog;
  const config =
    transport === "http"
      ? mcpConfigOf({ transport, name, url })
      : transport === "stdio"
        ? mcpConfigOf({ transport, name, executable, args })
        : mcpConfigOf({ transport, config: json });

  async function confirm() {
    if (saving) return;
    setSaving(true);
    setProblem(null);
    try {
      if (review) {
        onAdded(
          await botToolsIpc.mcpAddReviewed(
            botId,
            review.config,
            review.view.digest,
          ),
        );
        onClose();
      } else if (config) {
        setReview({ config, view: await botToolsIpc.mcpReview(botId, config) });
      }
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && !saving && onClose()}>
      <DialogContent className="max-h-[90dvh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{review ? text.reviewTitle : text.title}</DialogTitle>
          <DialogDescription>
            {review ? text.reviewHint : text.body}
          </DialogDescription>
        </DialogHeader>
        {review ? (
          <ul className="grid min-w-0 gap-1.5">
            {review.view.servers.map((server) => (
              <li
                key={server.name}
                className="min-w-0 rounded-md bg-muted/40 p-2.5"
              >
                <p className="break-all text-ui font-medium">{server.name}</p>
                <p className="truncate font-mono text-meta text-muted-foreground">
                  {server.target}
                </p>
                {review.view.replacing.includes(server.name) && (
                  <p className="mt-1 text-meta text-muted-foreground">
                    {text.replacing}
                  </p>
                )}
              </li>
            ))}
          </ul>
        ) : (
          <div className="grid min-w-0 gap-3">
            <Tabs
              value={transport}
              onValueChange={(value) => {
                if (value !== "http" && value !== "stdio" && value !== "json")
                  return;
                setTransport(value);
                setProblem(null);
              }}
            >
              <TabsList aria-label={text.transport}>
                <TabsTrigger value="http" disabled={saving}>
                  {text.http}
                </TabsTrigger>
                <TabsTrigger value="stdio" disabled={saving}>
                  {text.stdio}
                </TabsTrigger>
                <TabsTrigger value="json" disabled={saving}>
                  {text.import}
                </TabsTrigger>
              </TabsList>
            </Tabs>
            {transport !== "json" && (
              <label className="grid gap-1.5 text-ui">
                {text.name}
                <Input
                  autoComplete="off"
                  spellCheck={false}
                  maxLength={40}
                  value={name}
                  disabled={saving}
                  placeholder={text.namePlaceholder}
                  onChange={(event) => setName(event.target.value)}
                />
                <span className="text-meta text-muted-foreground">
                  {text.nameHint}
                </span>
              </label>
            )}
            {transport === "http" && (
              <label className="grid gap-1.5 text-ui">
                {text.url}
                <Input
                  type="url"
                  autoComplete="off"
                  spellCheck={false}
                  value={url}
                  disabled={saving}
                  placeholder={text.urlPlaceholder}
                  onChange={(event) => setUrl(event.target.value)}
                />
              </label>
            )}
            {transport === "stdio" && (
              <>
                <label className="grid gap-1.5 text-ui">
                  {text.command}
                  <Input
                    autoComplete="off"
                    spellCheck={false}
                    value={executable}
                    disabled={saving}
                    placeholder={text.commandPlaceholder}
                    onChange={(event) => setExecutable(event.target.value)}
                  />
                </label>
                <label className="grid gap-1.5 text-ui">
                  {text.args}
                  <Textarea
                    rows={3}
                    spellCheck={false}
                    value={args}
                    disabled={saving}
                    placeholder={text.argsPlaceholder}
                    onChange={(event) => setArgs(event.target.value)}
                  />
                  <span className="text-meta text-muted-foreground">
                    {text.commandHint}
                  </span>
                </label>
              </>
            )}
            {transport === "json" && (
              <label className="grid min-w-0 gap-1.5 text-ui">
                {text.label}
                <Textarea
                  value={json}
                  rows={7}
                  spellCheck={false}
                  placeholder={text.placeholder}
                  className="font-mono text-meta"
                  disabled={saving}
                  onChange={(event) => setJson(event.target.value)}
                />
                <span className="text-meta text-muted-foreground">
                  {text.importHint}
                </span>
              </label>
            )}
          </div>
        )}
        {problem && (
          <p role="alert" className="text-meta text-destructive">
            {problem}
          </p>
        )}
        <DialogFooter>
          <Button
            variant="outline"
            disabled={saving}
            onClick={() => {
              if (!review) onClose();
              else {
                setReview(null);
                setProblem(null);
              }
            }}
          >
            {review ? text.back : text.cancel}
          </Button>
          <Button
            disabled={(!config && !review) || saving}
            onClick={() => void confirm()}
          >
            {review ? text.add : text.review}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
