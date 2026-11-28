import { ArrowLeftIcon, NoteIcon } from "@phosphor-icons/react";

import { XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import type { TeamMember } from "@/team/team-fixtures";
import { TeamStatusIcon } from "@/team/TeamStatus";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

/**
 * A note picked on the team map, as the side panel shows it: its text, and the members it is linked to, each of which
 * opens its own sheet. A note has no browser and no tabs: the note is its whole context.
 */
export function TeamNotePanel({
  name,
  body,
  linked,
}: {
  name: string;
  body: string;
  /** The members the note is linked to, in the team's order. */
  linked: readonly TeamMember[];
}) {
  return (
    <>
      <header className="flex shrink-0 items-center gap-2 px-3 pt-3 pb-3">
        <TooltipIconButton
          label={copy.rightPanel.back}
          onClick={() => useTeamStore.getState().select(null)}
        >
          <ArrowLeftIcon weight="regular" />
        </TooltipIconButton>
        <NoteIcon
          aria-hidden
          className="size-4 shrink-0 text-muted-foreground"
        />
        <h2 className="min-w-0 flex-1 truncate text-ui font-semibold">
          {copy.team.note.label(name)}
        </h2>
        <TooltipIconButton
          label={copy.rightPanel.close}
          onClick={() => useRightPanelStore.getState().toggle(true)}
        >
          <XIcon />
        </TooltipIconButton>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <section
          aria-label={copy.team.note.bodyLabel}
          className="border-t border-hairline px-2.5 py-2.5"
        >
          <h3 className="px-1.5 text-nested font-semibold">
            {copy.team.note.bodyLabel}
          </h3>
          <p className="mt-1 px-1.5 text-nested break-words whitespace-pre-wrap">
            {body || copy.team.note.empty}
          </p>
        </section>
        <section
          aria-label={copy.team.note.linked}
          className="border-t border-hairline px-2.5 py-2.5"
        >
          <h3 className="px-1.5 text-nested font-semibold">
            {copy.team.note.linked}
          </h3>
          {linked.length === 0 ? (
            <p className="mt-1 px-1.5 text-nested text-muted-foreground">
              {copy.team.note.noLinks}
            </p>
          ) : (
            <ul className="mt-1 grid grid-cols-1 gap-0.5">
              {linked.map((member) => (
                <li key={member.id}>
                  <button
                    type="button"
                    aria-label={copy.team.rowLabel(
                      member.role,
                      copy.team.status[member.status],
                    )}
                    onClick={() => useTeamStore.getState().select(member.id)}
                    className="flex h-8 w-full items-center gap-2 rounded-md px-1.5 text-left text-nested hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
                  >
                    <span className="min-w-0 flex-1 truncate">
                      {member.role}
                    </span>
                    <span className="flex shrink-0 items-center gap-1.5 text-meta text-muted-foreground">
                      <TeamStatusIcon status={member.status} />
                      {copy.team.status[member.status]}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
    </>
  );
}
