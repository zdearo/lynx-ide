import { useId, useRef, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { TeamNoteRichEditor } from "@/team/TeamNoteRichEditor";
import {
  emptyNoteCreation,
  useTeamNoteCreations,
} from "@/team/team-note-creations";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

const text = copy.team.note;

/** The same composer lives inline in Notes and can be opened directly from the map. */
export function TeamNoteCreate({
  worktree,
  fromMap = false,
  onClose,
  onCreated,
}: {
  worktree: string;
  fromMap?: boolean;
  onClose: () => void;
  onCreated: (name: string) => void;
}) {
  const nameId = useId();
  const pinId = useId();
  const draft =
    useTeamNoteCreations((state) => state.drafts[worktree]) ??
    emptyNoteCreation;
  const [saving, setSaving] = useState(false);
  const busy = useRef(false);
  const [duplicate, setDuplicate] = useState(false);
  const nameInput = useRef<HTMLInputElement>(null);
  const pin = fromMap || draft.pinToMap;
  const dirty = Boolean(draft.name || draft.body || draft.pinToMap);

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const name = draft.name.trim();
    if (busy.current || !name) return;
    busy.current = true;
    setSaving(true);
    try {
      const result = await useTeamStore
        .getState()
        .saveNote(worktree, name, null, draft.body, { pinToMap: pin });
      if (result === "saved") {
        useTeamNoteCreations.getState().clear(worktree);
        onCreated(name);
      } else if (result === "conflict") {
        setDuplicate(true);
        requestAnimationFrame(() => nameInput.current?.focus());
      }
    } finally {
      busy.current = false;
      setSaving(false);
    }
  };

  return (
    <form onSubmit={submit} className="flex min-w-0 flex-col gap-3">
      <div className="grid gap-1.5">
        <Label htmlFor={nameId}>{text.nameLabel}</Label>
        <Input
          ref={nameInput}
          id={nameId}
          autoFocus
          value={draft.name}
          placeholder={text.namePlaceholder}
          onChange={(event) => {
            setDuplicate(false);
            useTeamNoteCreations
              .getState()
              .update(worktree, { name: event.target.value });
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.ctrlKey && !event.metaKey) {
              event.preventDefault();
              event.currentTarget.form
                ?.querySelector<HTMLElement>(
                  '[aria-label="' + text.bodyLabel + '"]',
                )
                ?.focus();
            }
          }}
          aria-invalid={duplicate || undefined}
          aria-describedby={duplicate ? nameId + "-error" : undefined}
          maxLength={60}
          required
          readOnly={saving}
        />
        {duplicate && (
          <p
            id={nameId + "-error"}
            role="alert"
            className="text-meta text-destructive"
          >
            {text.exists}
          </p>
        )}
      </div>
      <div className="grid min-w-0 gap-1.5">
        <span className="text-nested font-medium">{text.bodyLabel}</span>
        <TeamNoteRichEditor
          label={text.bodyLabel}
          value={draft.body}
          readOnly={saving}
          onChange={(body) =>
            useTeamNoteCreations.getState().update(worktree, { body })
          }
          onSave={() => nameInput.current?.form?.requestSubmit()}
        />
      </div>
      {!fromMap && (
        <div className="flex items-center gap-2">
          <Switch
            id={pinId}
            checked={pin}
            disabled={saving}
            size="sm"
            onCheckedChange={(checked) =>
              useTeamNoteCreations
                .getState()
                .update(worktree, { pinToMap: checked })
            }
          />
          <Label htmlFor={pinId}>{text.showOnMap}</Label>
        </div>
      )}
      <div className="flex flex-wrap items-center justify-end gap-2">
        {dirty && (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="mr-auto text-muted-foreground"
            disabled={saving}
            onClick={() => {
              useTeamNoteCreations.getState().clear(worktree);
              onClose();
            }}
          >
            {text.discardDraft}
          </Button>
        )}
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={onClose}
          disabled={saving}
        >
          {dirty ? text.closeDraft : text.cancel}
        </Button>
        <Button type="submit" size="sm" disabled={saving || !draft.name.trim()}>
          {text.createSubmit}
        </Button>
      </div>
    </form>
  );
}
