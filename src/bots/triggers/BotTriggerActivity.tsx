import { useEffect, useState } from "react";
import { ArrowUpRightIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import type { BotTriggerView } from "@/bindings";
import { useBotsStore } from "@/bots/bots-store";
import { botTriggerApi } from "@/bots/triggers/trigger-api";
import { threadFromRun, type TriggerApi } from "@/bots/triggers/trigger-model";
import { Button } from "@/components/ui/button";
import { botTriggers as text } from "@/ui-copy/bot-triggers";

export function BotTriggerActivity({
  botId,
  api = botTriggerApi,
  onOpenConversation,
}: {
  botId: string;
  api?: TriggerApi;
  onOpenConversation?: () => void;
}) {
  const [view, setView] = useState<BotTriggerView>();
  useEffect(() => {
    let active = true;
    let pending = false;
    async function read() {
      if (pending) return;
      pending = true;
      try {
        const result = await api(botId, { action: "list" });
        if (active) setView(result);
      } catch {
        // Treat a temporarily unavailable list separately from a failed run.
      } finally {
        pending = false;
      }
    }
    void read();
    const clock = window.setInterval(() => void read(), 5000);
    return () => {
      active = false;
      window.clearInterval(clock);
    };
  }, [api, botId]);
  if (!view?.runs.length) return null;

  async function open(thread: string) {
    const store = useBotsStore.getState();
    try {
      await store.loadThreads(botId);
      const current = useBotsStore.getState();
      if (!current.threadsByBot[botId]?.some((row) => row.id === thread))
        throw new Error(text.activityOpenError);
      if (current.selectedId !== botId) current.select(botId);
      current.selectThread(botId, thread);
      onOpenConversation?.();
    } catch {
      toast.error(text.activityOpenError);
    }
  }

  return (
    <section
      aria-label={text.activity}
      className="space-y-1.5 border-b border-sidebar-border p-3"
      data-bot-trigger-activity
    >
      <h3 className="text-nested font-semibold">{text.activity}</h3>
      <ul className="divide-y divide-sidebar-border">
        {view.runs.slice(0, 5).map((run) => {
          const thread = threadFromRun(botId, run.conversation);
          const trigger = view.triggers.find((row) => row.id === run.triggerId);
          return (
            <li
              className="grid min-w-0 gap-0.5 py-1.5"
              key={run.id}
              data-bot-trigger-run
            >
              <span className="break-words text-nested font-medium">
                {trigger?.config.name ?? text.triggerRemoved}
              </span>
              <span className="text-meta text-muted-foreground">
                {text.labels[run.event]} · {text.runStatus[run.status]} ·{" "}
                {new Date(run.at * 1000).toLocaleString()}
              </span>
              {run.detail && (
                <span className="break-words text-meta text-muted-foreground">
                  {run.detail}
                </span>
              )}
              {thread && (
                <Button
                  size="xs"
                  variant="ghost"
                  className="w-fit"
                  onClick={() => void open(thread)}
                >
                  {text.openConversation}
                  <ArrowUpRightIcon aria-hidden="true" />
                </Button>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
