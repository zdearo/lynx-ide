import { useState } from "react";
import { CaretRightIcon, ShieldCheckIcon } from "@phosphor-icons/react";

import { BotCommandsSection } from "@/bots/BotCommandsSection";
import { BotMcpSection } from "@/bots/BotMcpSection";
import { BotSkillsSection } from "@/bots/BotSkillsSection";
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

export function BotToolsPanel({ botId }: { botId: string }) {
  const [open, setOpen] = useState(false);
  const text = copy.bots.tools;
  return (
    <div className="grid min-w-0 gap-5 p-3" data-bot-tools={botId}>
      <BotMcpSection botId={botId} inline />
      <BotSkillsSection botId={botId} inline />
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogTrigger asChild>
          <button
            type="button"
            className="flex min-w-0 items-center gap-2 rounded-md border border-sidebar-border px-3 py-2.5 text-left text-ui hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
          >
            <ShieldCheckIcon
              aria-hidden="true"
              className="shrink-0 text-muted-foreground"
            />
            <span className="min-w-0 flex-1 font-medium">
              {text.permissions}
            </span>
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
            defaultValue="execution"
            activationMode="manual"
            className="min-w-0"
          >
            <TabsList variant="line" className="max-w-full">
              <TabsTrigger value="execution">{text.execution}</TabsTrigger>
              <TabsTrigger value="approvals">{text.approvals}</TabsTrigger>
              <TabsTrigger value="commands">{text.commands}</TabsTrigger>
            </TabsList>
            <TabsContent value="execution">
              <BotExecutionPanel key={botId} botId={botId} />
            </TabsContent>
            <TabsContent value="approvals" className="py-2">
              <McpRulesSection botId={botId} />
            </TabsContent>
            <TabsContent value="commands" className="py-2">
              <BotCommandsSection botId={botId} />
            </TabsContent>
          </Tabs>
        </DialogContent>
      </Dialog>
    </div>
  );
}
