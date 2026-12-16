import {
  ArrowLeftIcon,
  ChatCircleIcon,
  CornersInIcon,
  CornersOutIcon,
} from "@phosphor-icons/react";

import type { QueryView } from "@/bindings";
import { BotWorkList } from "@/bots/activity/BotWorkList";
import { BotAvatar } from "@/bots/BotAvatar";
import { useBotsStore } from "@/bots/bots-store";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TerminalWindowIcon, XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import type { TeamMember } from "@/team/team-fixtures";
import { hasTask } from "@/team/team-hierarchy";
import { reportWorktreeOf } from "@/team/team-report";
import { TeamQueryList } from "@/team/TeamQueryList";
import { TeamReportPanel } from "@/team/TeamReportPanel";
import { TeamStatusIcon } from "@/team/TeamStatus";
import { botOf, engineOf, openMember, useTeamStore } from "@/team/team-store";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";

/**
 * The member picked on the team map, as the side panel details it: its status and task, its terminal or chat, its last
 * report with the files that turn changed, and the questions it takes part in.
 */
export function TeamMemberPanel({
  member,
  queries,
  roleOf,
}: {
  member: TeamMember;
  /** The questions this member asks or is asked. */
  queries: readonly QueryView[];
  roleOf: (memberId: string) => string;
}) {
  const bots = useBotsStore((state) => state.bots);
  const bot = botOf(member, bots);
  const open = useTeamStore((state) => state.openIds.includes(member.id));
  const focused = useTeamStore(
    (state) => state.focusedTerminalId === member.id,
  );
  // Focus mode is for an open terminal with a live session.
  const canFocus = useTerminalStore(
    (state) =>
      open &&
      member.kind === "agent" &&
      member.sessionId !== null &&
      state.sessions.some((session) => session.id === member.sessionId),
  );
  const isBot = member.kind === "bot";
  const engine = engineOf(member, bots);

  return (
    <>
      <header className="flex shrink-0 items-center gap-2 px-3 pt-3 pb-3">
        <TooltipIconButton
          label={copy.rightPanel.back}
          // Back to the overview only: the pick and a focused terminal stay.
          onClick={() => useTeamStore.getState().showDetails(null)}
        >
          <ArrowLeftIcon weight="regular" />
        </TooltipIconButton>
        {isBot ? (
          <BotAvatar
            seed={member.botId}
            name={member.role}
            color={bot?.color ?? "graphite"}
          />
        ) : !member.harness && member.sessionId ? (
          <TerminalWindowIcon aria-hidden className="size-4 shrink-0" />
        ) : (
          <AgentBrandIcon
            harness={member.harness}
            className="size-4 shrink-0"
          />
        )}
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-ui font-semibold">{member.role}</h2>
          {engine && (
            <p className="truncate text-meta text-muted-foreground">{engine}</p>
          )}
        </div>
        <TooltipIconButton
          label={copy.rightPanel.close}
          onClick={() => useRightPanelStore.getState().toggle(true)}
        >
          <XIcon />
        </TooltipIconButton>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="flex items-center gap-2 border-t border-hairline px-4 py-2.5 text-nested">
          <TeamStatusIcon status={member.status} />
          {copy.team.status[member.status]}
        </div>
        <section
          aria-label={copy.team.task}
          className="border-t border-hairline px-2.5 py-2.5"
        >
          <h3 className="px-1.5 text-nested font-semibold">{copy.team.task}</h3>
          <p className="mt-1 px-1.5 text-nested break-words whitespace-pre-wrap">
            {hasTask(member) ? member.task : copy.team.noTask}
          </p>
          <div className="mt-2 flex gap-1.5">
            <Button
              type="button"
              variant="secondary"
              size="sm"
              className="min-w-0 flex-1"
              onClick={() =>
                open
                  ? useTeamStore.getState().closeTerminal(member.id)
                  : openMember(member.id)
              }
            >
              {isBot ? (
                <ChatCircleIcon aria-hidden />
              ) : (
                <TerminalWindowIcon aria-hidden />
              )}
              {terminalLabelOf(isBot, open)}
            </Button>
            {canFocus && (
              <Button
                type="button"
                variant="secondary"
                size="sm"
                className="min-w-0 flex-1"
                onClick={() =>
                  useTeamStore
                    .getState()
                    .focusTerminal(focused ? null : member.id)
                }
              >
                {focused ? (
                  <CornersInIcon aria-hidden />
                ) : (
                  <CornersOutIcon aria-hidden />
                )}
                {focused ? copy.team.exitFocus : copy.team.focusTerminal}
              </Button>
            )}
          </div>
        </section>
        {/* Keyed by member: the files list is open or shut for one member's report, not carried to the next. */}
        <TeamReportPanel
          key={member.id}
          role={member.role}
          worktree={reportWorktreeOf(member)}
          report={member.lastMessage ?? null}
        />
        <TeamQueryList views={queries} roleOf={roleOf} />
        {isBot && bot && (
          <BotWorkList
            key={`work:${member.id}`}
            bot={bot}
            worktree={member.worktree}
            compact
          />
        )}
      </div>
    </>
  );
}

/** The terminal button's words: a bot has a chat, an agent a terminal, and the button says what it does next. */
function terminalLabelOf(isBot: boolean, open: boolean): string {
  if (isBot) return open ? copy.team.closeChat : copy.team.openChat;
  return open ? copy.team.closeTerminal : copy.team.openTerminal;
}
