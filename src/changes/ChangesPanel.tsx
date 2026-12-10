import type { KeyboardEvent } from "react";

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
import { useRemoteFetch } from "@/changes/use-remote-fetch";
import { refreshWorktreeGit } from "@/changes/refresh-worktree-git";
import { useChangesStore } from "@/changes/changes-store";
import { useDialogStore } from "@/dialog-store";
import { useEditorStore } from "@/editor/editor-store";
import { FilterStrip } from "@/components/SegmentedControl";
import { cn } from "@/lib/utils";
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

  const remote = isSshWorktreeKey(worktreePath);
  useRemoteFetch(remote ? null : worktreePath);

  if (!selected || !worktreePath) {
    return (
      <p className="px-3 py-3 text-ui text-muted-foreground">
        {copy.changes.noWorktree}
      </p>
    );
  }

  const path = worktreePath;
  const sections = changeSections(changes?.files ?? []);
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
    const rows = [
      ...event.currentTarget.querySelectorAll<HTMLElement>(
        "[data-change-path]",
      ),
    ];
    const index = rows.findIndex((row) => row === document.activeElement);
    if (index < 0) return;
    const move = (to: number) => {
      event.preventDefault();
      rows[Math.max(0, Math.min(rows.length - 1, to))]?.focus();
    };
    switch (event.key) {
      case "ArrowDown":
        move(index + 1);
        break;
      case "ArrowUp":
        move(index - 1);
        break;
      case "Home":
        move(0);
        break;
      case "End":
        move(rows.length - 1);
        break;
    }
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
            onClick={() => void refreshWorktreeGit(path)}
          >
            <ArrowsClockwiseIcon />
          </TooltipIconButton>
        </div>
      )}

      <FilterStrip
        label={copy.changes.views.label}
        options={(["changes", "commits"] as const).map((id) => ({
          value: id,
          label: copy.changes.views[id],
        }))}
        value={view}
        onChange={setView}
      />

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
            className="min-h-0 flex-1 overflow-y-auto [scrollbar-width:thin]"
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
                      {!remote && STAGE_ALL.has(section.id) && (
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
                      <div
                        id={listId}
                        role="tree"
                        aria-labelledby={`changes-${section.id}`}
                      >
                        {section.entries.map((entry) => (
                          <ChangeRow
                            key={rowKey(entry, section.id)}
                            entry={entry}
                            open={
                              entry.file.path === activePath &&
                              section.id === selectedSection
                            }
                            focusable={
                              sectionIndex === 0 && entry === section.entries[0]
                            }
                            index={indexActionFor(section.id, entry)}
                            onDiscard={
                              !remote && STAGE_ALL.has(section.id)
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
                        ))}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </div>
      {remote ? (
        <p className="border-t border-sidebar-border px-3 py-2 text-meta text-muted-foreground">
          {copy.changes.sshActions}
        </p>
      ) : (
        <CommitArea worktreePath={path} stagedCount={stagedCount} />
      )}
    </div>
  );
}
