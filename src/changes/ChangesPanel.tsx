import { useMemo, useState, type KeyboardEvent } from "react";
import { flushSync } from "react-dom";
import { ChangeTree } from "@/changes/ChangeTree";

import { ArrowUUpLeftIcon, ArrowsClockwiseIcon } from "@phosphor-icons/react";
import { CaretRightIcon, PlusIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  changeSections,
  type ChangeEntry,
  type ChangeSectionId,
} from "@/changes/change-sections";
import { useCollapsedChangeSections } from "@/changes/change-section-collapse";
import { ChangeRow, type IndexAction } from "@/changes/ChangeRow";
import { CommitArea } from "@/changes/commits/CommitArea";
import { CommitList } from "@/changes/commits/CommitList";
import { useChangesViewStore } from "@/changes/changes-view-store";
import { stageFile, stageFiles, unstageFile } from "@/changes/change-actions";
import { fetchWorktreeGit, useRemoteFetch } from "@/changes/use-remote-fetch";
import { refreshWorktreeGit } from "@/changes/refresh-worktree-git";
import { useChangesStore } from "@/changes/changes-store";
import { useDialogStore } from "@/dialog-store";
import { useEditorStore } from "@/editor/editor-store";
import { FilterStrip } from "@/components/SegmentedControl";
import { cn } from "@/lib/utils";
import { ExpandSectionButton } from "@/right-panel/ExpandSectionButton";
import { copy } from "@/ui-copy";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import { useSelectedWorktree } from "@/workspace/worktrees/use-selected-worktree";
import { worktreeLabel } from "@/workspace/worktrees/worktree-label";

/** Sections whose files can all be staged at once. Conflicts are resolved by hand, not staged. */
const STAGE_ALL: ReadonlySet<ChangeSectionId> = new Set([
  "changes",
  "untracked",
]);

/** Conflicts and staged files stay open: they are what needs a look before a commit. */
const FOLDABLE: ReadonlySet<ChangeSectionId> = new Set([
  "changes",
  "untracked",
]);

const rowKey = (entry: ChangeEntry, section: string) =>
  `${section}:${entry.file.path}`;

/** The files that changed in the selected worktree, grouped as Git groups them. */
export function ChangesPanel({
  embedded = false,
  compact = false,
}: {
  embedded?: boolean;
  compact?: boolean;
}) {
  const selected = useSelectedWorktree();
  const worktreePath = selected?.worktree.path ?? null;
  const changes = useChangesStore((state) =>
    worktreePath ? state.byWorktree[worktreePath] : undefined,
  );
  const activePath = useEditorStore((state) =>
    worktreePath ? state.active[worktreePath] : null,
  );
  const activeSection = useEditorStore((state) =>
    worktreePath
      ? state.files[worktreePath]?.find(
          (file) => file.path === state.active[worktreePath],
        )?.changeSection
      : null,
  );
  const view = useChangesViewStore((state) => state.view);
  const setView = useChangesViewStore((state) => state.setView);
  const collapsed = useCollapsedChangeSections((state) => state.collapsed);
  const toggleSection = useCollapsedChangeSections((state) => state.toggle);

  const sections = useMemo(
    () => changeSections(changes?.files ?? []),
    [changes?.files],
  );
  const [focused, setFocused] = useState<{
    section: ChangeSectionId;
    path: string;
  } | null>(null);
  const visible = sections.filter(
    ({ id }) => !FOLDABLE.has(id) || !collapsed[id],
  );
  const focusedSection = visible.find(({ id }) => id === focused?.section);
  const focusedIndex =
    focusedSection?.entries.findIndex(
      (entry) => entry.file.path === focused?.path,
    ) ?? -1;
  const tabSection = focusedIndex < 0 ? visible[0]?.id : focusedSection?.id;

  const remote = isSshWorktreeKey(worktreePath);
  useRemoteFetch(worktreePath);

  if (!selected || !worktreePath) {
    return (
      <p className="px-3 py-3 text-ui text-muted-foreground">
        {copy.changes.noWorktree}
      </p>
    );
  }

  const path = worktreePath;

  // A file opened outside this list can still have a row here. Pick at most one.
  const selectedSection =
    activeSection ??
    sections.find((section) =>
      section.entries.some((entry) => entry.file.path === activePath),
    )?.id;
  const count = changes?.files.length ?? 0;
  // The totals add what each row shows, so the summary and the rows agree.
  const totals = sections
    .flatMap((section) => section.entries)
    .reduce(
      (sum, entry) => ({
        added: sum.added + (entry.lines?.added ?? 0),
        removed: sum.removed + (entry.lines?.removed ?? 0),
      }),
      { added: 0, removed: 0 },
    );

  function show(
    entry: ChangeEntry,
    section: ChangeSectionId,
    preview: boolean,
  ) {
    void useEditorStore.getState().open(path, entry.file.path, {
      preview,
      view: "diff",
      originalPath: entry.file.originalPath,
      changeSection: section,
    });
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (
      !(event.target instanceof HTMLElement) ||
      !event.target.hasAttribute("data-change-path")
    )
      return;
    const sectionIndex = visible.findIndex(
      (section) => section.id === tabSection,
    );
    if (sectionIndex < 0) return;
    let section = visible[sectionIndex];
    let position = Math.max(0, focusedIndex);
    switch (event.key) {
      case "ArrowDown":
        if (position + 1 < section.entries.length) position++;
        else if (visible[sectionIndex + 1]) {
          section = visible[sectionIndex + 1];
          position = 0;
        }
        break;
      case "ArrowUp":
        if (position > 0) position--;
        else if (sectionIndex > 0) {
          section = visible[sectionIndex - 1];
          position = section.entries.length - 1;
        }
        break;
      case "Home":
        section = visible[0];
        position = 0;
        break;
      case "End":
        section = visible[visible.length - 1];
        position = section.entries.length - 1;
        break;
      default:
        return;
    }
    event.preventDefault();
    // The destination can be thousands of rows outside the mounted window.
    flushSync(() =>
      setFocused({
        section: section.id,
        path: section.entries[position].file.path,
      }),
    );
    event.currentTarget
      .querySelector<HTMLElement>('[data-change-path][tabindex="0"]')
      ?.focus();
  }

  const loadingFirstTime = !changes || (changes.status === "loading" && !count);
  const stagedCount = changes?.files.filter((file) => file.staged).length ?? 0;

  // Staged files leave the index from their own section; changes and untracked files go in.
  function indexActionFor(
    section: ChangeSectionId,
    entry: ChangeEntry,
  ): IndexAction | undefined {
    if (section === "staged") {
      return {
        kind: "unstage",
        onRun: () => void unstageFile(path, entry.file),
      };
    }
    if (section === "changes" || section === "untracked") {
      return { kind: "stage", onRun: () => void stageFile(path, entry.file) };
    }
    return undefined;
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      {!embedded && (
        <div className="flex h-8 shrink-0 items-center justify-between pr-1.5 pl-3">
          <h2 className="min-w-0 truncate text-xs font-medium text-muted-foreground">
            {copy.changes.title}
            <span className="font-normal">
              {" "}
              · {worktreeLabel(selected.worktree).text}
            </span>
          </h2>
          <TooltipIconButton
            label={copy.changes.refresh}
            onClick={() =>
              void (remote ? fetchWorktreeGit(path) : refreshWorktreeGit(path))
            }
          >
            <ArrowsClockwiseIcon />
          </TooltipIconButton>
        </div>
      )}

      <div className="flex shrink-0 items-end">
        <div className="min-w-0 flex-1">
          <FilterStrip
            label={copy.changes.views.label}
            options={(["changes", "commits"] as const).map((id) => ({
              value: id,
              label: copy.changes.views[id],
            }))}
            value={view}
            onChange={setView}
          />
        </div>
        {compact && (
          <div className="flex h-8 shrink-0 items-center border-b border-hairline pr-2">
            <ExpandSectionButton section="changes" />
          </div>
        )}
      </div>

      <div className={cn("flex min-h-0 flex-col", !compact && "flex-1")}>
        {compact && view === "changes" && sections.length > 0 && (
          <p className="px-3 pt-2.5 pb-1 text-meta text-muted-foreground tabular-nums">
            {copy.changes.summary(count, totals.added, totals.removed)}
          </p>
        )}
        {view === "commits" ? (
          <CommitList worktreePath={path} />
        ) : changes?.status === "error" && !count ? (
          <div
            className="flex flex-col items-start gap-2.5 px-3 py-3"
            role="alert"
          >
            <div className="min-w-0 w-full space-y-1">
              <p className="text-ui text-destructive">
                {copy.changes.loadFailed}
              </p>
              <p className="text-meta break-words text-muted-foreground">
                {changes.error}
              </p>
            </div>
            <Button
              variant="outline"
              size="sm"
              onClick={() => void useChangesStore.getState().refresh(path)}
            >
              {copy.changes.retry}
            </Button>
          </div>
        ) : loadingFirstTime ? (
          <p
            className="px-3 py-3 text-ui text-muted-foreground"
            aria-busy="true"
          >
            {copy.changes.loading}
          </p>
        ) : sections.length === 0 ? (
          <p className="px-3 py-3 text-ui text-muted-foreground">
            {copy.changes.clean}
          </p>
        ) : (
          <div
            data-change-scroll
            className="relative min-h-0 flex-1 overflow-y-auto [scrollbar-width:thin]"
          >
            <div
              role="group"
              aria-label={copy.changes.list}
              onKeyDown={onKeyDown}
              className={cn("px-1.5 pb-2", !compact && "pt-1.5")}
            >
              {sections.map((section, sectionIndex) => {
                const foldable = FOLDABLE.has(section.id);
                const open = !foldable || !collapsed[section.id];
                const listId = `changes-${section.id}-list`;
                const title = (
                  <>
                    {copy.changes.sections[section.id]}
                    <span className="font-normal tabular-nums">
                      {section.entries.length}
                    </span>
                  </>
                );
                return (
                  <div
                    key={section.id}
                    className={cn(
                      sectionIndex > 0 && "mt-2 border-t border-hairline pt-2",
                    )}
                  >
                    <div className="flex h-6 items-center">
                      <h3
                        id={`changes-${section.id}`}
                        className="flex h-6 min-w-0 flex-1 items-center text-meta font-semibold text-foreground"
                      >
                        {foldable ? (
                          <button
                            type="button"
                            aria-expanded={open}
                            aria-controls={open ? listId : undefined}
                            onClick={() => toggleSection(section.id)}
                            className="flex h-full min-w-0 flex-1 items-center gap-1.5 rounded-md pl-1.5 text-left outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/60 focus-visible:ring-inset"
                          >
                            <CaretRightIcon
                              aria-hidden
                              className={cn(
                                "size-3.5 shrink-0 transition-transform",
                                open && "rotate-90",
                              )}
                            />
                            {title}
                          </button>
                        ) : (
                          <span className="flex items-center gap-1.5 pl-1.5">
                            {title}
                          </span>
                        )}
                      </h3>
                      {STAGE_ALL.has(section.id) && (
                        <TooltipIconButton
                          label={copy.changes.discard.all(
                            copy.changes.sections[section.id],
                          )}
                          className="size-5 shrink-0"
                          onClick={() =>
                            useDialogStore.getState().askDiscard({
                              worktreePath: path,
                              paths: section.entries.map(
                                (entry) => entry.file.path,
                              ),
                            })
                          }
                        >
                          <ArrowUUpLeftIcon />
                        </TooltipIconButton>
                      )}
                      {STAGE_ALL.has(section.id) && (
                        <TooltipIconButton
                          label={copy.changes.stageAll(
                            copy.changes.sections[section.id],
                          )}
                          className="mr-1 size-5 shrink-0"
                          onClick={() =>
                            void stageFiles(
                              path,
                              section.entries.map((entry) => entry.file.path),
                            )
                          }
                        >
                          <PlusIcon />
                        </TooltipIconButton>
                      )}
                    </div>
                    {open && (
                      <ChangeTree
                        section={section}
                        pinned={
                          tabSection === section.id
                            ? Math.max(0, focusedIndex)
                            : 0
                        }
                      >
                        {(entry, position) => (
                          <ChangeRow
                            key={rowKey(entry, section.id)}
                            entry={entry}
                            position={position}
                            total={section.entries.length}
                            onFocus={() =>
                              setFocused({
                                section: section.id,
                                path: entry.file.path,
                              })
                            }
                            open={
                              entry.file.path === activePath &&
                              section.id === selectedSection
                            }
                            focusable={
                              section.id === tabSection &&
                              position === Math.max(0, focusedIndex)
                            }
                            index={indexActionFor(section.id, entry)}
                            onDiscard={
                              STAGE_ALL.has(section.id)
                                ? () =>
                                    useDialogStore.getState().askDiscard({
                                      worktreePath: path,
                                      paths: [entry.file.path],
                                    })
                                : undefined
                            }
                            onPreview={() => show(entry, section.id, true)}
                            onPin={() => show(entry, section.id, false)}
                          />
                        )}
                      </ChangeTree>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </div>
      <CommitArea key={path} worktreePath={path} stagedCount={stagedCount} />
    </div>
  );
}
