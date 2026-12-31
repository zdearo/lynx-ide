import { toast } from "sonner";

import {
  commands,
  type BotSummary,
  type ChannelSummary,
  type ChatMessage,
} from "@/bindings";
import { useDecisionNavigation } from "@/bots/activity/decision-navigation";
import { useChatAsks } from "@/bots/activity/use-chat-asks";
import { useRunningCommands } from "@/bots/activity/use-running-commands";
import { BotWorkList } from "@/bots/activity/BotWorkList";
import { channelWorkOrigin } from "@/bots/activity/activity-model";
import { CommandsList } from "@/bots/activity/BackgroundCommandList";
import { BotConnectionActivity } from "@/bots/connections/BotConnectionActivity";
import { BotTriggerActivity } from "@/bots/triggers/BotTriggerActivity";
import {
  selectedBotOf,
  selectedChannelOf,
  useBotsStore,
} from "@/bots/bots-store";
import type { McpApprovalView } from "@/bots/mcp-approval/mcp-approval-model";
import { ArrowUpRightIcon } from "@phosphor-icons/react";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

export function BotActivityPanel({
  thread,
  decisions,
  toolApprovals,
  onReveal,
  onToolApproval,
  bot: subjectBot,
  channel: subjectChannel,
}: {
  thread: string;
  decisions: readonly ChatMessage[];
  toolApprovals: readonly McpApprovalView[];
  onReveal: () => void;
  onToolApproval: (id: string) => void;
  /** Explicit subjects for a detached bot pane, instead of the window's picked bot or channel. */
  bot?: BotSummary | null;
  channel?: ChannelSummary | null;
}) {
  const pickedBot = useBotsStore(selectedBotOf);
  const pickedChannel = useBotsStore(selectedChannelOf);
  const bots = useBotsStore((state) => state.bots);
  const bot = subjectBot === undefined ? pickedBot : subjectBot;
  const channel = subjectChannel === undefined ? pickedChannel : subjectChannel;
  return (
    <div className="h-full min-h-0 overflow-y-auto">
      <DecisionInbox
        thread={thread}
        decisions={decisions}
        toolApprovals={toolApprovals}
        onReveal={onReveal}
        onToolApproval={onToolApproval}
      />
      {bot && (
        <>
          <BotWorkList key={`work:${bot.id}`} bot={bot} inspector="bot" />
          <BackgroundCommands key={`commands:${bot.id}`} botId={bot.id} />
          <BotConnectionActivity key={`connections:${bot.id}`} botId={bot.id} />
          <BotTriggerActivity
            key={`triggers:${bot.id}`}
            botId={bot.id}
            onOpenConversation={onReveal}
          />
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
              inspector="channel"
            />
          ))}
    </div>
  );
}

function DecisionInbox({
  thread,
  decisions,
  toolApprovals,
  onReveal,
  onToolApproval,
}: {
  thread: string;
  decisions: readonly ChatMessage[];
  toolApprovals: readonly McpApprovalView[];
  onReveal: () => void;
  onToolApproval: (id: string) => void;
}) {
  const asks = useChatAsks(thread);
  const count = decisions.length + toolApprovals.length + asks.length;
  if (!count) return null;
  const copyText = copy.bots.activity;
  const rowClass =
    "flex w-full min-w-0 items-center justify-between gap-2 rounded-md px-2 py-1.5 text-left text-nested hover:bg-sidebar-accent focus-visible:ring-2 focus-visible:ring-ring";
  return (
    <section
      className="space-y-1.5 border-b border-sidebar-border px-3 py-3"
      aria-label={copyText.group.needs}
    >
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-nested font-semibold">{copyText.group.needs}</h3>
        <span className="rounded-full bg-warning/10 px-1.5 text-meta text-warning tabular-nums">
          {count}
        </span>
      </div>
      <p className="text-meta text-muted-foreground">
        {copyText.inThisConversation}
      </p>
      <ul className="space-y-0.5">
        {decisions.map(({ id, text }) => (
          <li key={id}>
            <button
              type="button"
              className={rowClass}
              onClick={() => {
                onReveal();
                useDecisionNavigation.setState({
                  target: { thread, message: id },
                });
              }}
            >
              <span className="truncate">{text || copyText.openDecision}</span>
              <ArrowUpRightIcon
                aria-hidden="true"
                className="size-3.5 shrink-0 text-muted-foreground"
              />
            </button>
          </li>
        ))}
        {asks.map((ask) => (
          <li key={`${ask.chat}:${ask.id}`}>
            <button
              type="button"
              className={rowClass}
              onClick={() => {
                onReveal();
                // After a drawer has closed.
                requestAnimationFrame(() =>
                  document
                    .querySelector(`[data-chat-ask="${ask.id}"]`)
                    ?.scrollIntoView({ block: "nearest" }),
                );
              }}
            >
              <span className="truncate">{ask.label}</span>
              <ArrowUpRightIcon
                aria-hidden="true"
                className="size-3.5 shrink-0 text-muted-foreground"
              />
            </button>
          </li>
        ))}
        {toolApprovals.map((approval) => (
          <li key={approval.id}>
            <button
              type="button"
              className={rowClass}
              onClick={() => onToolApproval(approval.id)}
            >
              <span className="truncate">
                {copyText.inspectToolApproval}: {approval.tool}
              </span>
              <ArrowUpRightIcon
                aria-hidden="true"
                className="size-3.5 shrink-0 text-muted-foreground"
              />
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** The explicit stop control for background commands remains available without worker polling. */
function BackgroundCommands({ botId }: { botId: string }) {
  const rows = useRunningCommands(botId);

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
