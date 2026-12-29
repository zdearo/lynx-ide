import { MagnifyingGlassIcon, NoteIcon, PlusIcon } from "@phosphor-icons/react";
import { useCallback, useLayoutEffect, useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";
import { TeamNoteCreate } from "@/team/TeamNoteCreate";
import { TeamNotePanel } from "@/team/TeamNotePanel";
import { useTeamNoteCreations } from "@/team/team-note-creations";
import { teamNoteKey, useTeamNoteDrafts } from "@/team/team-note-drafts";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";
import { ExpandSectionButton } from "@/right-panel/ExpandSectionButton";

const text = copy.team.note;

export function TeamNotesPanel({
  worktree,
  expanded = false,
}: {
  worktree: string;
  expanded?: boolean;
}) {
  const allNotes = useTeamStore((state) => state.notes);
  const selectedNote = useTeamStore((state) => state.selectedNote);
  const selectNote = useTeamStore((state) => state.selectNote);
  const creating = useTeamNoteCreations(
    (state) => state.drafts[worktree]?.open === true,
  );
  const hasCreationDraft = useTeamNoteCreations((state) => {
    const draft = state.drafts[worktree];
    return Boolean(draft?.name || draft?.body || draft?.pinToMap);
  });
  const drafts = useTeamNoteDrafts((state) => state.drafts);
  const [query, setQuery] = useState("");
  const detailTitle = useRef<HTMLHeadingElement>(null);
  const newNote = useRef<HTMLButtonElement>(null);
  const entries = useRef(new Map<string, HTMLButtonElement>());
  const focusAfterPick = useRef<"detail" | { noteKey: string } | null>(null);
  const requestFocus = useCallback((target: "detail" | { noteKey: string }) => {
    focusAfterPick.current = target;
  }, []);
  // Only explicit navigation within this panel moves focus, not mount/resize or a pick from the Team map.
  useLayoutEffect(() => {
    const pending = focusAfterPick.current;
    if (!pending) return;
    focusAfterPick.current = null;
    if (pending === "detail") detailTitle.current?.focus();
    else (entries.current.get(pending.noteKey) ?? newNote.current)?.focus();
  });
  const notes = allNotes.filter((note) => note.worktree === worktree);
  const selected =
    selectedNote?.worktree === worktree
      ? notes.find((note) => note.name === selectedNote.name)
      : undefined;
  const closeCreation = () => {
    requestFocus(selected ? "detail" : { noteKey: "" });
    useTeamNoteCreations.getState().update(worktree, { open: false });
  };
  const normalized = query.trim().toLowerCase();
  const filtered = notes.filter((note) =>
    [note.name, note.body].some((field) =>
      field.toLowerCase().includes(normalized),
    ),
  );

  return (
    <div className="@container flex min-h-0 flex-1 flex-col">
      <div
        className={cn(
          "grid min-h-0 flex-1 grid-cols-1",
          expanded &&
            "@min-[42rem]:grid-cols-[minmax(12rem,18rem)_minmax(0,1fr)]",
        )}
      >
        <section
          aria-label={text.tab}
          className={cn(
            "min-h-0 min-w-0 flex-col overflow-hidden",
            selected || creating ? "hidden" : "flex",
            expanded &&
              "@min-[42rem]:flex @min-[42rem]:border-r @min-[42rem]:border-hairline",
          )}
        >
          <header className="flex shrink-0 items-center justify-between gap-2 px-3 py-2.5">
            <span className="min-w-0 truncate text-nested font-medium">
              {text.count(notes.length)}
            </span>
            <div className="flex shrink-0 items-center gap-1">
              <Button
                ref={newNote}
                type="button"
                size="sm"
                variant="outline"
                onClick={() =>
                  useTeamNoteCreations
                    .getState()
                    .update(worktree, { open: true })
                }
                disabled={creating}
              >
                <PlusIcon />{" "}
                {hasCreationDraft && !creating ? text.resumeDraft : text.create}
              </Button>
              {!expanded && <ExpandSectionButton section="notes" />}
            </div>
          </header>
          {notes.length > 0 && (
            <div className="relative shrink-0 px-3 pb-2">
              <MagnifyingGlassIcon
                aria-hidden
                className="pointer-events-none absolute top-2 left-5 size-3.5 text-muted-foreground"
              />
              <Input
                type="search"
                aria-label={text.search}
                placeholder={text.search}
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                className="h-7 pl-7 text-nested"
              />
            </div>
          )}
          {filtered.length ? (
            <ul className="min-h-0 space-y-1 overflow-y-auto px-3 pb-3">
              {filtered.map((note) => {
                const key = teamNoteKey(note);
                const draft = drafts[key];
                return (
                  <li key={key}>
                    <button
                      ref={(element) => {
                        if (element) entries.current.set(key, element);
                        else entries.current.delete(key);
                      }}
                      type="button"
                      aria-current={
                        selected?.name === note.name ? "true" : undefined
                      }
                      onClick={() => {
                        if (selected?.name === note.name && !creating) {
                          detailTitle.current?.focus();
                          return;
                        }
                        requestFocus("detail");
                        if (creating)
                          useTeamNoteCreations
                            .getState()
                            .update(worktree, { open: false });
                        selectNote(
                          { worktree, name: note.name },
                          { revealContext: false },
                        );
                      }}
                      className={cn(
                        "grid w-full min-w-0 grid-cols-[auto_minmax(0,1fr)] items-start gap-x-2 rounded-md border border-transparent px-2 py-2 text-left outline-none hover:bg-muted/50 focus-visible:ring-2 focus-visible:ring-ring",
                        selected?.name === note.name &&
                          "border-hairline bg-card",
                      )}
                    >
                      <NoteIcon
                        aria-hidden
                        className="mt-0.5 size-3.5 text-muted-foreground"
                      />
                      <span className="grid min-w-0 gap-0.5">
                        <span
                          className="truncate text-nested font-medium"
                          title={note.name}
                        >
                          {note.name}
                        </span>
                        {draft && draft.text !== draft.base && (
                          <span className="text-meta text-muted-foreground">
                            {text.unsaved}
                          </span>
                        )}
                        {note.body && (
                          <span className="line-clamp-2 text-meta break-words text-muted-foreground">
                            {note.body}
                          </span>
                        )}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          ) : (
            <p className="px-3 py-2 text-nested text-muted-foreground">
              {notes.length ? text.noMatches : text.emptyList}
            </p>
          )}
        </section>
        {creating ? (
          <section
            aria-label={text.create}
            className="min-h-0 min-w-0 flex-1 overflow-auto"
          >
            <header className="border-b border-hairline px-3 py-2.5">
              <h2 className="text-ui font-semibold">{text.create}</h2>
              <p className="mt-0.5 text-meta text-muted-foreground">
                {text.newDraftHint}
              </p>
            </header>
            <div className="p-3">
              <TeamNoteCreate
                worktree={worktree}
                onClose={closeCreation}
                onCreated={(name) => {
                  if (
                    useWorkspaceStore.getState().selectedWorktreePath !==
                    worktree
                  )
                    return;
                  requestFocus("detail");
                  selectNote({ worktree, name }, { revealContext: false });
                }}
              />
            </div>
          </section>
        ) : selected ? (
          <TeamNotePanel
            key={teamNoteKey(selected)}
            note={selected}
            titleRef={detailTitle}
            onBack={() => {
              requestFocus({ noteKey: teamNoteKey(selected) });
              selectNote(null);
            }}
            showClose={false}
          />
        ) : (
          expanded && (
            <p className="hidden px-5 py-4 text-nested text-muted-foreground @min-[42rem]:block">
              {text.chooseNote}
            </p>
          )
        )}
      </div>
    </div>
  );
}
