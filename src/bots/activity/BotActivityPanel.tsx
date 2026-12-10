import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import { commands, events, type RunningCommand } from "@/bindings";
import {
  isPending,
  visibleDecisionMessages,
} from "@/bots/access-request-model";
import { botThread, threadOf, useBotChatStore } from "@/bots/bot-chat-store";
import { useDecisionNavigation } from "@/bots/activity/decision-navigation";
import { BotWorkList } from "@/bots/activity/BotWorkList";
import { channelWorkOrigin } from "@/bots/activity/activity-model";
import { CommandsList } from "@/bots/activity/BackgroundCommandList";
import { ThreadSidebar } from "@/bots/ThreadSidebar";
import {
  selectedBotOf,
  selectedChannelOf,
  shownThreadOf,
  useBotsStore,
} from "@/bots/bots-store";
import { McpApprovalList } from "@/bots/mcp-approval/McpApprovalList";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

export function BotActivityPanel() {
  const bot = useBotsStore(selectedBotOf);
  const channel = useBotsStore(selectedChannelOf);
  const bots = useBotsStore((state) => state.bots);
  const thread = useBotsStore((state) =>
    bot ? shownThreadOf(state, bot.id) : null,
  );
  return (
    <div className="h-full min-h-0 overflow-y-auto">
      {bot && (
        <>
          {thread && <DecisionInbox thread={botThread(bot.id, thread)} />}
          {thread && (
            <McpApprovalList
              botId={bot.id}
              conversation={{ kind: "thread", id: thread }}
              className="px-3 pb-2"
            />
          )}
          <BotWorkList key={`work:${bot.id}`} bot={bot} />
          <BackgroundCommands key={`commands:${bot.id}`} botId={bot.id} />
        </>
      )}
      {channel &&
        bots
          ?.filter((member) => channel.members.includes(member.id))
          .map((member) => (
            <BotWorkList
              key={member.id}
              bot={member}
              origin={channelWorkOrigin(member.id, channel.id)}
            />
          ))}
    </div>
  );
}

function DecisionInbox({ thread }: { thread: string }) {
  const messages = useBotChatStore((state) => threadOf(state, thread).messages);
  const pendingRequests = useBotChatStore(
    (state) => threadOf(state, thread).pendingRequests,
  );
  const draining = useBotChatStore((state) => threadOf(state, thread).draining);
  const decisions = useMemo(() => {
    const rows = new Map(
      [...(pendingRequests ?? []), ...(messages ?? [])]
        .filter((message) => message.request)
        .map((message) => [message.id, message]),
    );
    return visibleDecisionMessages([...rows.values()], draining).filter(
      (message) => message.request && isPending(message.request),
    );
  }, [messages, pendingRequests, draining]);

  if (!decisions.length) return null;
  const copyText = copy.bots.activity;
  return (
    <section
      className="space-y-1 border-b border-border px-3 py-3"
      aria-label={copyText.group.needs}
    >
      <h2 className="text-ui font-semibold">{copyText.group.needs}</h2>
      <ul className="space-y-1">
        {decisions.map(({ id, text }) => (
          <li key={id}>
            <button
              type="button"
              className="w-full min-w-0 truncate rounded-sm px-1.5 py-1 text-left text-nested hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring"
              onClick={() =>
                useDecisionNavigation.setState({
                  target: { thread, message: id },
                })
              }
            >
              {text || copyText.openDecision}
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

export function BotConversationsPanel() {
  const bot = useBotsStore(selectedBotOf);
  return bot ? (
    <ThreadSidebar key={bot.id} bot={bot} className="h-full" />
  ) : null;
}

/** The explicit stop control for background commands remains available without worker polling. */
function BackgroundCommands({ botId }: { botId: string }) {
  const [rows, setRows] = useState<RunningCommand[]>([]);
  useEffect(() => {
    let live = true;
    let revision = 0;
    const refresh = () => {
      const next = ++revision;
      void unwrap(commands.botsRunningCommands(botId)).then(
        (found) => {
          if (live && revision === next) setRows(found);
        },
        () => {},
      );
    };
    refresh();
    const exits = events.terminalExit.listen(refresh);
    const activity = events.botCommandsChanged.listen(({ payload }) => {
      if (payload.bot === botId) refresh();
    });
    return () => {
      live = false;
      void exits.then((dispose) => dispose());
      void activity.then((dispose) => dispose());
    };
  }, [botId]);

  if (!rows.length) return null;
  return (
    <div className="px-3 pb-3">
      <CommandsList
        running={rows}
        onStop={(session) => {
          void unwrap(commands.botsStopCommand(botId, session)).catch(
            (error: unknown) =>
              toast.error(copy.bots.agents.commands.stopFailed, {
                description: errorMessage(error),
              }),
          );
        }}
      />
    </div>
  );
}
