import { memo, useCallback, useEffect, useState } from "react";
import { toast } from "sonner";

import {
  bindTeamBotThread,
  useTeamBotThreads,
} from "@/bots/activity/team-bot-threads";
import { botThread } from "@/bots/bot-chat-store";
import { shownThreadOf, useBotsStore } from "@/bots/bots-store";
import { Conversation } from "@/bots/Conversation";
import { McpApprovalList } from "@/bots/mcp-approval/McpApprovalList";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/error-message";
import type { TeamAgent, TeamMember } from "@/team/team-fixtures";
import { isSeededMember, useTeamStore } from "@/team/team-store";
import { TerminalView } from "@/terminal/TerminalView";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";

/**
 * What an expanded card shows under its title: an agent's terminal, a bot's chat, or what a member without a session
 * shows in its place. The title and the close button belong to the card.
 */
export function TeamNodeBody({
  member,
  active,
  onScreen,
  resizeLive,
}: {
  member: TeamMember;
  active: boolean;
  onScreen: boolean;
  resizeLive: boolean;
}) {
  if (member.kind === "bot")
    return (
      <BotChatBody
        memberId={member.id}
        botId={member.botId}
        role={member.role}
        onScreen={onScreen}
      />
    );
  return (
    <AgentBody
      member={member}
      active={active}
      onScreen={onScreen}
      resizeLive={resizeLive}
    />
  );
}

function AgentBody({
  member,
  active,
  onScreen,
  resizeLive,
}: {
  member: TeamAgent;
  active: boolean;
  onScreen: boolean;
  resizeLive: boolean;
}) {
  // Of the open terminals, the picked one takes the keyboard.
  const focused = useTeamStore((state) => state.selectedId === member.id);
  const session = useTerminalStore((state) =>
    member.sessionId
      ? state.sessions.find((candidate) => candidate.id === member.sessionId)
      : undefined,
  );

  if (member.sessionId === null && isSeededMember(member.id)) {
    return (
      <div className="flex min-h-0 flex-1 flex-col bg-background">
        <p className="border-b px-3 py-1.5 text-meta text-muted-foreground">
          {copy.team.simulatedTerminal}
        </p>
        <div className="min-h-0 flex-1 overflow-y-auto p-3 font-mono text-ui">
          {member.output.map((line, index) => (
            <p key={index} className="break-words">
              {line}
            </p>
          ))}
        </div>
      </div>
    );
  }

  if (!session) {
    return <ClosedAgentBody member={member} />;
  }

  // Once attached, a terminal stays mounted; off-screen cards can defer the initial attachment.
  return (
    <div className="flex min-h-0 flex-1 flex-col bg-background">
      <TerminalView
        terminalId={session.id}
        active={active}
        focused={focused}
        inView={onScreen}
        resizeLive={resizeLive}
      />
    </div>
  );
}

/**
 * The body of an agent whose session is gone for good: a session that was open when the app quit is restored from its
 * own screen instead. It starts a new agent in the same worktree.
 */
function ClosedAgentBody({ member }: { member: TeamAgent }) {
  const [starting, setStarting] = useState(false);

  const revive = () => {
    setStarting(true);
    void useTeamStore
      .getState()
      .reviveMember(member.id)
      .finally(() => setStarting(false));
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col items-start gap-2 bg-background p-3">
      <p className="text-meta text-muted-foreground">
        {copy.team.terminalClosed}
      </p>
      <Button size="sm" disabled={starting} onClick={revive}>
        {copy.team.startAgain}
      </Button>
      <p className="text-meta text-muted-foreground">
        {copy.team.startAgainHint}
      </p>
    </div>
  );
}

/**
 * A bot's conversation, in the same conversation view the Bots view uses, without its own thread list.
 * The node keeps its own conversation when Bots changes selection.
 */
const BotChatBody = memo(function BotChatBody({
  memberId,
  botId,
  role,
  onScreen,
}: {
  memberId: string;
  botId: string;
  role: string;
  onScreen: boolean;
}) {
  const text = copy.bots.chat;
  const bot = useBotsStore(
    (state) => state.bots?.find((candidate) => candidate.id === botId) ?? null,
  );
  const loadThreads = useBotsStore((state) => state.loadThreads);
  const pinned = useTeamBotThreads((state) => state[memberId]);
  const thread = useBotsStore((state) =>
    state.threadsByBot[botId]?.some(({ id }) => id === pinned)
      ? pinned
      : shownThreadOf(state, botId),
  );
  useEffect(() => {
    if (thread && thread !== pinned) bindTeamBotThread(memberId, thread);
  }, [memberId, pinned, thread]);
  const [hasFocus, setHasFocus] = useState(false);
  const resolveBot = useCallback(() => bot, [bot]);

  useEffect(() => {
    loadThreads(botId).catch((error: unknown) =>
      toast.error(copy.bots.threads.loadFailed, {
        description: errorMessage(error),
      }),
    );
  }, [botId, loadThreads]);

  return (
    <div
      className="flex min-h-0 flex-1 flex-col bg-background"
      onFocus={() => setHasFocus(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget))
          setHasFocus(false);
      }}
    >
      <p className="sr-only">{text.log(bot?.name ?? role)}</p>
      {bot && thread && (
        <Conversation
          key={thread}
          thread={botThread(botId, thread)}
          label={text.log(bot.name)}
          placeholder={text.placeholder(bot.name)}
          empty={text.empty(bot.name)}
          loadFailed={text.loadFailed}
          botOf={resolveBot}
          renderActive={onScreen || hasFocus}
          wideReplies
          boundedHistory
          approvals={
            onScreen || hasFocus ? (
              <McpApprovalList
                botId={bot.id}
                conversation={{ kind: "thread", id: thread }}
                className="max-h-[min(9rem,35%)] shrink-0 overflow-y-auto px-3 pt-2"
              />
            ) : null
          }
        />
      )}
    </div>
  );
});
