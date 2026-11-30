import { useState } from "react";

import type { TeamNote } from "@/bindings";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

/** Edits a note against the text it held when this editor opened. */
export function TeamNoteEditor({
  note: { name, worktree, body },
  onDone,
}: {
  note: TeamNote;
  onDone: () => void;
}) {
  const [conflict, setConflict] = useState(false);
  const [draft, setDraft] = useState(body);
  const [base] = useState(body);
  const [saving, setSaving] = useState(false);

  const save = async (expected: string) => {
    if (saving) return;
    setSaving(true);
    try {
      const result = await useTeamStore
        .getState()
        .saveNote(worktree, name, expected, draft);
      if (result === "saved") onDone();
      else if (result === "conflict") setConflict(true);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="flex flex-col gap-2">
      {conflict && (
        <div role="alert" className="flex flex-col gap-1">
          <p className="text-nested text-destructive">{copy.team.note.moved}</p>
          <p className="text-meta max-h-24 overflow-auto wrap-anywhere whitespace-pre-wrap text-muted-foreground">
            {copy.team.note.current}: {body || copy.team.note.empty}
          </p>
        </div>
      )}
      <Textarea
        aria-label={copy.team.note.label(name)}
        value={draft}
        readOnly={saving}
        onChange={(event) => setDraft(event.target.value)}
        onKeyDown={(event) => {
          // Escape stays in the editor: a stray key must not drop the text.
          if (event.key === "Escape") event.stopPropagation();
          else if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
            event.preventDefault();
            if (!conflict) void save(base);
          }
        }}
        autoFocus
        className="text-nested min-h-24 max-h-64"
      />
      <div className="flex justify-end gap-2">
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={onDone}
          disabled={saving}
        >
          {copy.team.note.cancel}
        </Button>
        {conflict ? (
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={saving}
            onClick={() => void save(body)}
          >
            {copy.team.note.saveAnyway}
          </Button>
        ) : (
          <Button
            type="button"
            size="sm"
            disabled={saving}
            onClick={() => void save(base)}
          >
            {copy.team.note.save}
          </Button>
        )}
      </div>
    </div>
  );
}
