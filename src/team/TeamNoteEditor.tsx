import { useState } from "react";

import type { TeamNote } from "@/bindings";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import {
  clearTeamNoteDraft,
  newTeamNoteDraft,
  teamNoteKey,
  useTeamNoteDrafts,
} from "@/team/team-note-drafts";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

/** Edits a note against the text it held when this editor opened. */
export function TeamNoteEditor({
  note,
  onDone,
}: {
  note: TeamNote;
  onDone?: () => void;
}) {
  const { body, name, worktree } = note;
  const key = teamNoteKey(note);
  // The map can open the editor directly, before a draft exists.
  const [initial] = useState(() => newTeamNoteDraft(body));
  const draft = useTeamNoteDrafts((state) => state.drafts[key]) ?? initial;
  const { base, conflict, saving, text } = draft;
  const noteCopy = copy.team.note;

  const save = async (expected: string) => {
    const store = useTeamNoteDrafts.getState();
    const current = store.drafts[key] ?? draft;
    if (current.saving) return;
    store.setDraft(key, { ...current, saving: true });
    try {
      const result = await useTeamStore
        .getState()
        .saveNote(worktree, name, expected, current.text);
      if (result === "saved") {
        clearTeamNoteDraft(note);
        onDone?.();
      } else if (result === "conflict") {
        store.setDraft(key, { ...current, conflict: true });
      }
    } finally {
      const latest = useTeamNoteDrafts.getState().drafts[key];
      if (latest?.saving) store.setDraft(key, { ...latest, saving: false });
    }
  };

  return (
    <div className="flex flex-col gap-2">
      {conflict && (
        <div role="alert" className="flex flex-col gap-1">
          <p className="text-nested text-destructive">{noteCopy.moved}</p>
          <p className="text-meta max-h-24 overflow-auto wrap-anywhere whitespace-pre-wrap text-muted-foreground">
            {noteCopy.current}: {body || noteCopy.empty}
          </p>
        </div>
      )}
      <Textarea
        aria-label={noteCopy.label(name)}
        value={text}
        readOnly={saving}
        onChange={(event) =>
          useTeamNoteDrafts.getState().setDraft(key, {
            ...draft,
            text: event.target.value,
          })
        }
        onKeyDown={(event) => {
          if (event.key === "Escape") event.stopPropagation();
          else if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
            event.preventDefault();
            if (!conflict) void save(base);
          }
        }}
        autoFocus
        className="text-nested min-h-32 max-h-96"
      />
      <div className="flex flex-wrap items-center justify-end gap-2">
        {text !== base && (
          <span className="mr-auto text-meta text-muted-foreground">
            {noteCopy.unsaved}
          </span>
        )}
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={() => {
            clearTeamNoteDraft(note);
            onDone?.();
          }}
          disabled={saving}
        >
          {text !== base ? noteCopy.discardDraft : noteCopy.cancel}
        </Button>
        {conflict ? (
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={saving}
            onClick={() => void save(body)}
          >
            {noteCopy.saveAnyway}
          </Button>
        ) : (
          <Button
            type="button"
            size="sm"
            disabled={saving}
            onClick={() => void save(base)}
          >
            {noteCopy.save}
          </Button>
        )}
      </div>
    </div>
  );
}
