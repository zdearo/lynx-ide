import { ArrowLeftIcon, NoteIcon } from "@phosphor-icons/react";
import { useState } from "react";

import type { TeamNote } from "@/bindings";
import { PencilSimpleIcon, XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { TeamNoteEditor } from "@/team/TeamNoteEditor";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

/** The text of the note picked on the map, with an inline editor. */
export function TeamNotePanel({ note }: { note: TeamNote }) {
  const { name, body } = note;
  const [editing, setEditing] = useState(false);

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
        {!editing && (
          <TooltipIconButton
            label={copy.team.note.edit}
            onClick={() => setEditing(true)}
          >
            <PencilSimpleIcon />
          </TooltipIconButton>
        )}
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
          {editing ? (
            <div className="mt-2 px-1.5">
              <TeamNoteEditor note={note} onDone={() => setEditing(false)} />
            </div>
          ) : (
            <p className="mt-1 px-1.5 text-nested break-words whitespace-pre-wrap">
              {body || copy.team.note.empty}
            </p>
          )}
        </section>
      </div>
    </>
  );
}
