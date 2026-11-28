import { NoteIcon } from "@phosphor-icons/react";
import { useEffect, useId, useRef, useState } from "react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import { PencilSimpleIcon, XIcon } from "@/components/icons/line-icons";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import type { StepState } from "@/team/team-steps";
import { useTeamStore } from "@/team/team-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { copy } from "@/ui-copy";

/** A member a note can be linked to: its id and its role. */
export interface NoteMember {
  id: string;
  role: string;
}

/** A linked member, with its step state (null when it has no task). */
export interface LinkedNoteMember extends NoteMember {
  state: StepState | null;
}

export interface TeamNoteNodeProps {
  name: string;
  /** The note's text as the backend has it now. */
  body: string;
  linked: LinkedNoteMember[];
  /** Whether the text moved on while this note was being edited. */
  conflict: boolean;
  onSave: (expected: string, body: string) => Promise<boolean>;
  onRemove: () => void;
  onUnlink: (memberId: string) => void;
  onCancel: () => void;
}

/**
 * A note the team shares, drawn as a card: its text, the members it is linked to and where each step stands. The
 * editor keeps what is typed until Cancel or a save: Escape only leaves the editor's keys to it, so a text is never
 * lost by a stray key. A text that moved on meanwhile is shown beside the editor; saving again then replaces it on
 * purpose.
 */
export function TeamNoteNode({
  name,
  body,
  linked,
  conflict,
  onSave,
  onRemove,
  onUnlink,
  onCancel,
}: TeamNoteNodeProps) {
  // The editor's text, and the text the edit began from: that is what a save asks the backend to still find.
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(body);
  const [base, setBase] = useState(body);
  const [confirming, setConfirming] = useState(false);
  const [saving, setSaving] = useState(false);
  const cancel = () => {
    setEditing(false);
    onCancel();
  };

  const begin = () => {
    setDraft(body);
    setBase(body);
    setEditing(true);
  };

  const save = async (expected: string) => {
    if (saving) return;
    setSaving(true);
    try {
      if (await onSave(expected, draft)) setEditing(false);
    } finally {
      setSaving(false);
    }
  };

  // The side panel shows the note in its context: the worktree is the one whose map the note is drawn on.
  const showDetails = () => {
    const worktree = useWorkspaceStore.getState().selectedWorktreePath;
    if (worktree) useTeamStore.getState().selectNote({ worktree, name });
  };

  return (
    <section
      aria-label={copy.team.note.label(name)}
      className="flex min-w-0 flex-col gap-2 rounded-lg border bg-card p-3"
    >
      <header className="flex h-6 items-center gap-1.5">
        <h3 className="min-w-0 flex-1 truncate text-ui font-medium">{name}</h3>
        <TooltipIconButton
          label={copy.team.note.details}
          className="size-6 shrink-0"
          onClick={showDetails}
        >
          <NoteIcon />
        </TooltipIconButton>
        {!editing && (
          <>
            <TooltipIconButton
              label={copy.team.note.edit}
              className="size-6 shrink-0"
              onClick={begin}
            >
              <PencilSimpleIcon />
            </TooltipIconButton>
            {confirming ? (
              <Button
                type="button"
                variant="destructive"
                size="sm"
                onClick={onRemove}
              >
                {copy.team.note.confirmRemove}
              </Button>
            ) : (
              <TooltipIconButton
                label={copy.team.note.remove}
                className="size-6 shrink-0"
                onClick={() => setConfirming(true)}
              >
                <XIcon />
              </TooltipIconButton>
            )}
          </>
        )}
      </header>

      {editing ? (
        <div className="flex flex-col gap-2">
          {conflict && (
            <div role="alert" className="flex flex-col gap-1">
              <p className="text-nested text-destructive">
                {copy.team.note.moved}
              </p>
              <p className="text-meta max-h-24 overflow-auto wrap-anywhere whitespace-pre-wrap text-muted-foreground">
                {copy.team.note.current}: {body || copy.team.note.empty}
              </p>
            </div>
          )}
          <Textarea
            aria-label={copy.team.note.label(name)}
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
            onKeyDown={(event) => {
              // Escape stays in the editor: a stray key must not drop the text.
              if (event.key === "Escape") event.stopPropagation();
              else if (
                event.key === "Enter" &&
                (event.ctrlKey || event.metaKey)
              ) {
                event.preventDefault();
                if (!conflict) void save(base);
              }
            }}
            autoFocus
            className="text-nested min-h-24 max-h-64"
          />
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" size="sm" onClick={cancel}>
              {copy.team.note.cancel}
            </Button>
            {conflict ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={saving}
                onClick={() => {
                  // Saving again on purpose: the editor now starts from the current text.
                  setBase(body);
                  void save(body);
                }}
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
      ) : (
        <NoteText body={body} />
      )}

      {linked.length > 0 && (
        <ul aria-label={copy.team.note.linked} className="flex flex-col gap-1">
          {linked.map((member) => (
            <li key={member.id} className="flex min-w-0 items-center gap-2">
              <span className="text-nested min-w-0 flex-1 truncate">
                {member.role}
              </span>
              {member.state && (
                <span className="text-meta text-muted-foreground">
                  {copy.team.steps[member.state]}
                </span>
              )}
              <TooltipIconButton
                label={copy.team.note.unlink(member.role)}
                className="size-5 shrink-0"
                onClick={() => onUnlink(member.id)}
              >
                <XIcon />
              </TooltipIconButton>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

const PREVIEW_HEIGHT = 96;
const EXPANDED_HEIGHT = 288;

function NoteText({ body }: { body: string }) {
  const id = useId();
  const text = useRef<HTMLParagraphElement>(null);
  const [height, setHeight] = useState(0);
  const [expanded, setExpanded] = useState(false);

  useEffect(() => {
    const paragraph = text.current;
    if (!paragraph) return;
    const measure = () => setHeight(paragraph.offsetHeight);
    const observer = new ResizeObserver(measure);
    measure();
    observer.observe(paragraph);
    return () => observer.disconnect();
  }, []);

  return (
    <>
      <div
        id={id}
        style={{ maxHeight: expanded ? EXPANDED_HEIGHT : PREVIEW_HEIGHT }}
        className={expanded ? "overflow-auto" : "overflow-hidden"}
        tabIndex={expanded && height > EXPANDED_HEIGHT ? 0 : undefined}
      >
        <p
          ref={text}
          className="text-nested wrap-anywhere whitespace-pre-wrap text-muted-foreground"
        >
          {body || copy.team.note.empty}
        </p>
      </div>
      {height > PREVIEW_HEIGHT && (
        <Button
          type="button"
          variant="ghost"
          size="xs"
          className="self-start"
          aria-expanded={expanded}
          aria-controls={id}
          onClick={() => setExpanded(!expanded)}
        >
          {expanded ? copy.team.note.showLess : copy.team.note.showMore}
        </Button>
      )}
    </>
  );
}
