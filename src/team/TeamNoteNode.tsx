import { NoteIcon } from "@phosphor-icons/react";
import { useEffect, useId, useRef, useState } from "react";

import type { TeamNote } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  CaretDownIcon,
  CaretUpIcon,
  PencilSimpleIcon,
  XIcon,
} from "@/components/icons/line-icons";
import { Button } from "@/components/ui/button";
import { TeamNoteEditor } from "@/team/TeamNoteEditor";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

/** A note the team shares, drawn as a card on the map. */
export function TeamNoteNode({ note }: { note: TeamNote }) {
  const { name, body, worktree } = note;
  const [editing, setEditing] = useState(false);
  const [confirming, setConfirming] = useState(false);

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
          onClick={() => useTeamStore.getState().selectNote({ worktree, name })}
        >
          <NoteIcon />
        </TooltipIconButton>
        {!editing && (
          <>
            <TooltipIconButton
              label={copy.team.note.edit}
              className="size-6 shrink-0"
              onClick={() => setEditing(true)}
            >
              <PencilSimpleIcon />
            </TooltipIconButton>
            {confirming ? (
              <Button
                type="button"
                variant="destructive"
                size="sm"
                onClick={() =>
                  void useTeamStore.getState().removeNote(worktree, name)
                }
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
        <TeamNoteEditor note={note} onDone={() => setEditing(false)} />
      ) : (
        <NoteText body={body} />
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
        <TooltipIconButton
          label={expanded ? copy.team.note.showLess : copy.team.note.showMore}
          size="xs"
          className="-mx-3 -mb-3 self-stretch rounded-t-none rounded-b-lg border-t-hairline text-muted-foreground focus-visible:ring-inset"
          aria-expanded={expanded}
          aria-controls={id}
          onClick={() => setExpanded(!expanded)}
        >
          {expanded ? (
            <CaretUpIcon aria-hidden />
          ) : (
            <CaretDownIcon aria-hidden />
          )}
        </TooltipIconButton>
      )}
    </>
  );
}
