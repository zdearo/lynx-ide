import { useState } from "react";
import { CaretRightIcon, ShieldCheckIcon } from "@phosphor-icons/react";

import { useBotsStore, usesThreadEngine } from "@/bots/bots-store";
import { BotCommandsSection } from "@/bots/BotCommandsSection";
import { McpRulesSection } from "@/bots/mcp-approval/McpRulesSection";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { copy } from "@/ui-copy";

import { BotExecutionPanel } from "./BotExecutionPanel";

/** MCP approval rules and, for the older engine, how and what the bot may run. */
export function BotPermissions({ botId }: { botId: string }) {
  const [open, setOpen] = useState(false);
  const text = copy.bots.tools;
  // An autonomous bot has no execution policy or command list; its MCP rules still ask.
  const threadEngine = useBotsStore((state) => usesThreadEngine(state, botId));
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <button
          type="button"
          className="flex min-w-0 items-center gap-2 rounded-md px-3 py-2.5 text-left text-ui hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring bg-muted/40"
        >
          <ShieldCheckIcon
            aria-hidden="true"
            className="shrink-0 text-muted-foreground"
          />
          <span className="min-w-0 flex-1 font-medium">{text.permissions}</span>
          <CaretRightIcon
            aria-hidden="true"
            className="size-3 shrink-0 text-muted-foreground"
          />
        </button>
      </DialogTrigger>
      <DialogContent className="max-h-[90dvh] overflow-y-auto sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>{text.permissions}</DialogTitle>
          <DialogDescription className="sr-only">
            {text.permissionsHint}
          </DialogDescription>
        </DialogHeader>
        <Tabs
          key={String(threadEngine)}
          defaultValue={threadEngine ? "execution" : "approvals"}
          activationMode="manual"
          className="min-w-0"
        >
          <TabsList className="max-w-full">
            {threadEngine && (
              <TabsTrigger value="execution">{text.execution}</TabsTrigger>
            )}
            <TabsTrigger value="approvals">{text.approvals}</TabsTrigger>
            {threadEngine && (
              <TabsTrigger value="commands">{text.commands}</TabsTrigger>
            )}
          </TabsList>
          {threadEngine && (
            <TabsContent value="execution">
              <BotExecutionPanel key={botId} botId={botId} />
            </TabsContent>
          )}
          <TabsContent value="approvals" className="py-2">
            <McpRulesSection botId={botId} />
          </TabsContent>
          {threadEngine && (
            <TabsContent value="commands" className="py-2">
              <BotCommandsSection botId={botId} />
            </TabsContent>
          )}
        </Tabs>
      </DialogContent>
    </Dialog>
  );
}
