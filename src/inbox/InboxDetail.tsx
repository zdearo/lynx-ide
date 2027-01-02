import { WorktreeMachine } from "@/remote/MachineBadge";
import type { HeldTrigger } from "@/bindings";
import { useHeldTriggerStore } from "@/bots/triggers/held-triggers-store";
import { toast } from "sonner";
import { useEffect, useRef } from "react";
import { ArrowSquareOutIcon } from "@phosphor-icons/react";

import { BotDecisions } from "@/bots/BotDecisions";
import { HostAsks } from "@/bots/HostAsks";
import { botOfChat, channelOfChat } from "@/chat/chat-store";
import { pairOf } from "@/chat/chat-transcript";
import { PermissionCard } from "@/chat/PermissionCard";
import { QuestionCard } from "@/chat/QuestionCard";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { Button } from "@/components/ui/button";
import { waiting } from "@/inbox/inbox-items";
import { useInboxStore } from "@/inbox/inbox-store";
import { revealInProject } from "@/inbox/reveal-worktree";
import { useInboxItems } from "@/inbox/use-inbox-items";
import { TopStripContent } from "@/navigation/TopStrip";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";

/** One decision, over the workspace. Esc goes back to it; the arrows walk the list. */
export function InboxDetail({ selected }: { selected: string }) {
  const items = useInboxItems();
  const index = items.findIndex((item) => item.key === selected);
  const item = items[index];
  const view = useRef<HTMLDivElement>(null);
  const last = useRef(0);

  // Resolved: the next one waiting takes its place, or the workspace comes back.
  useEffect(() => {
    if (index >= 0) {
      last.current = index;
      return;
    }
    const open = waiting(items);
    const next = open[Math.min(last.current, open.length - 1)];
    useInboxStore.getState().select(next?.key ?? null);
  }, [index, items]);
  // The terminal underneath must not keep the keyboard.
  useEffect(() => view.current?.focus(), [selected]);

  if (!item) return null;
  // Where opening it takes the person: the conversation, not the worker inside it.
  const origin = item.origin ?? item.chatId;
  const move = (step: number) => {
    const next = items[index + step];
    if (next) useInboxStore.getState().select(next.key);
  };

  return (
    <>
      <TopStripContent slot="page">
        <div className="flex h-7 min-w-0 items-center gap-1.5 rounded-md bg-muted px-2 text-ui">
          <button
            type="button"
            className="text-muted-foreground hover:text-foreground"
            onClick={() => useInboxStore.getState().select(null)}
          >
            {copy.inbox.title}
          </button>
          <span aria-hidden className="text-muted-foreground">
            /
          </span>
          <span className="truncate font-medium">{item.place}</span>
        </div>
      </TopStripContent>
      <div
        ref={view}
        tabIndex={-1}
        aria-label={copy.inbox.decision}
        role="region"
        onKeyDown={(event) => {
          if (event.key === "Escape") useInboxStore.getState().select(null);
          else if (event.key === "ArrowDown") move(1);
          else if (event.key === "ArrowUp") move(-1);
          else return;
          event.preventDefault();
        }}
        className="absolute inset-0 z-40 overflow-y-auto bg-background p-6 outline-none"
      >
        <article className="mx-auto grid max-w-2xl grid-cols-1 gap-4">
          <header className="grid gap-2">
            <h2 className="text-lg font-semibold">
              {item.title ?? copy.inbox.summary[item.kind]}
            </h2>
            <p className="flex flex-wrap items-center gap-2 text-meta text-muted-foreground">
              <span className="flex h-6 items-center gap-1.5 rounded-md bg-muted px-2">
                <AgentBrandIcon harness={item.harness} className="size-3.5" />
                {copy.inbox.status[item.kind]}
              </span>
              <span className="flex h-6 items-center rounded-md bg-muted px-2">
                {item.place}
              </span>
              <WorktreeMachine path={item.worktree} />
            </p>
          </header>
          {item.held ? (
            <p className="text-ui text-muted-foreground">
              {copy.inbox.held.explain(item.held.repository, item.held.sender)}
            </p>
          ) : item.limit ? (
            <p className="text-ui text-muted-foreground">
              {copy.inbox.privateLimit.explain}
            </p>
          ) : item.hostAsk ? (
            <HostAsks
              key={item.key}
              bot={item.hostAsk.bot}
              chat={item.hostAsk.chat}
              session={item.hostAsk.session}
            />
          ) : item.decisions ? (
            <BotDecisions
              bot={botOfChat(item.chatId!)!}
              thread={item.chatId!}
            />
          ) : item.permission ? (
            <PermissionCard chat={item.chatId!} item={item.permission} />
          ) : item.question ? (
            <QuestionCard chat={item.chatId!} item={item.question} />
          ) : (
            <p className="text-ui text-muted-foreground">
              {copy.inbox.explain[item.kind]}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            {item.held && <HeldActions item={item.held} />}
            <Button
              className={item.held ? "hidden" : undefined}
              variant={item.permission ? "outline" : "default"}
              onClick={() =>
                revealInProject(item.worktree, {
                  sessionId: item.sessionId,
                  chatId: origin,
                })
              }
            >
              <ArrowSquareOutIcon aria-hidden />
              {origin && pairOf(channelOfChat(origin) ?? "")
                ? copy.inbox.privateLimit.open
                : origin && channelOfChat(origin)
                  ? copy.inbox.openChannel
                  : origin && botOfChat(origin)
                    ? copy.inbox.openBot
                    : item.permission
                      ? copy.inbox.openProject
                      : copy.inbox.openAgent}
            </Button>
            {item.kind === "done" && item.sessionId && (
              <Button
                variant="ghost"
                onClick={() =>
                  useTerminalStore.getState().markSeen(item.sessionId!)
                }
              >
                {copy.inbox.markSeen}
              </Button>
            )}
          </div>
        </article>
      </div>
    </>
  );
}

function HeldActions({ item }: { item: HeldTrigger }) {
  const decide = (action: "run" | "dismiss") =>
    void useHeldTriggerStore
      .getState()
      .decide(item, action)
      .catch(() => toast.error(copy.inbox.held.failed));
  return (
    <>
      <Button onClick={() => decide("run")}>{copy.inbox.held.run}</Button>
      <Button variant="ghost" onClick={() => decide("dismiss")}>
        {copy.inbox.held.dismiss}
      </Button>
    </>
  );
}
