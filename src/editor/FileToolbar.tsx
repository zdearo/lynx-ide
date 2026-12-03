import type { ReactNode } from "react";
import type { ChangedFile, DiffSource } from "@/bindings";
import { stageFile, unstageFile } from "@/changes/change-actions";
import { adjacentChange } from "@/changes/change-sections";
import { changeOf, useChangesStore } from "@/changes/changes-store";
import { CaretRightIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { useDiffModeStore, type DiffMode } from "@/editor/diff-mode";
import {
  editorFilePath,
  openWorkingDiff,
  useEditorStore,
  type FileView,
  type OpenFile,
} from "@/editor/editor-store";
import { cn } from "@/lib/utils";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { copy } from "@/ui-copy";

function Segment<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: { id: T; label: string; disabled?: boolean }[];
  onChange: (id: T) => void;
}) {
  return (
    <div
      role="group"
      aria-label={label}
      className="flex items-center gap-0.5 rounded-md bg-muted p-0.5"
    >
      {options.map((option) => (
        <button
          key={option.id}
          type="button"
          aria-pressed={option.id === value}
          disabled={option.disabled}
          onClick={() => onChange(option.id)}
          className={cn(
            "h-5 rounded-sm px-2 text-meta outline-none focus-visible:ring-2 focus-visible:ring-ring/60 disabled:pointer-events-none disabled:opacity-50",
            option.id === value
              ? "bg-background text-foreground"
              : "text-muted-foreground hover:text-foreground",
          )}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

const COMPARE_KINDS = ["head", "staged", "unstaged", "base"] as const;

function compareSource(kind: DiffSource["kind"]): DiffSource {
  return kind === "commit" ? { kind: "head" } : { kind };
}

/** The strip above a file: its path, the switches, and in a review the steps and staging. */
export function FileToolbar({
  worktreePath,
  file,
  languagePicker,
}: {
  worktreePath: string;
  file: OpenFile;
  languagePicker?: ReactNode;
}) {
  const realPath = editorFilePath(file);
  const change = useChangesStore((state) =>
    changeOf(state.byWorktree[worktreePath], realPath),
  );
  const changes = useChangesStore(
    (state) => state.byWorktree[worktreePath]?.files,
  );
  const mode = useDiffModeStore((state) => state.mode);
  const setMode = useDiffModeStore((state) => state.setMode);
  // Steps and staging follow the worktree's own changes; an old commit's diff has neither.
  const review = file.view === "diff" && !file.commit && changes !== undefined;
  const previous = review ? adjacentChange(changes, realPath, -1) : null;
  const next = review ? adjacentChange(changes, realPath, 1) : null;
  const canStage =
    review && change !== undefined && change.unstaged !== "conflicted";

  function open(target: ChangedFile) {
    if (file.reviewPath) {
      void openWorkingDiff(worktreePath, target.path, target.originalPath);
      return;
    }
    void useEditorStore.getState().open(worktreePath, target.path, {
      preview: true,
      view: "diff",
      originalPath: target.originalPath,
    });
  }

  // A file with an unstaged change gets staged; one that is only staged goes back out.
  function toggleStaged(target: ChangedFile) {
    if (target.unstaged) void stageFile(worktreePath, target);
    else void unstageFile(worktreePath, target);
  }

  return (
    <div
      role="toolbar"
      aria-label={copy.editor.toolbar}
      className="flex min-h-8 shrink-0 flex-wrap items-center gap-x-2 gap-y-1 border-b border-border bg-background px-3 py-1 text-ui"
    >
      <span
        className="min-w-0 flex-1 truncate font-mono text-meta text-muted-foreground"
        title={realPath}
      >
        {realPath}
      </span>
      {languagePicker}
      {file.commit && (
        <span className="shrink-0 rounded-sm bg-muted px-1.5 text-meta font-mono text-muted-foreground">
          {copy.diff.commitTab(file.commit.hash)}
        </span>
      )}
      {file.view === "diff" && !file.commit && (
        <Segment<DiffSource["kind"]>
          label={copy.diff.compareGroup}
          value={file.diffSource.kind}
          onChange={(kind) =>
            useEditorStore
              .getState()
              .setDiffSource(worktreePath, file.path, compareSource(kind))
          }
          options={COMPARE_KINDS.map((id) => ({
            id,
            label: copy.diff.compare[id],
          }))}
        />
      )}
      {file.view === "diff" && (
        <Segment<DiffMode>
          label={copy.diff.modeGroup}
          value={mode}
          onChange={setMode}
          options={[
            { id: "unified", label: copy.diff.unified },
            { id: "split", label: copy.diff.split },
          ]}
        />
      )}
      {file.reviewPath ? (
        <Button
          variant="ghost"
          size="sm"
          onClick={() => {
            useRightPanelStore.getState().expandSection(null);
            void useEditorStore
              .getState()
              .open(worktreePath, realPath, { view: "edit" });
          }}
        >
          {copy.files.open}
        </Button>
      ) : (
        <Segment<FileView>
          label={copy.editor.viewGroup}
          value={file.view}
          onChange={(view) => {
            // Editing leaves the expanded review: the editor shows the same file, still open.
            if (view === "edit") {
              useRightPanelStore.getState().expandSection(null);
            }
            useEditorStore.getState().setView(worktreePath, file.path, view);
          }}
          options={[
            {
              id: "edit",
              label: copy.editor.viewEdit,
              disabled:
                Boolean(file.commit) ||
                file.imageUrl !== null ||
                (file.status === "error" && file.view !== "edit"),
            },
            {
              id: "diff",
              label: copy.editor.viewDiff,
              disabled:
                file.imageUrl !== null ||
                (!change && file.view !== "diff" && !file.commit),
            },
          ]}
        />
      )}
      {previous && (
        <TooltipIconButton
          label={copy.diff.previous}
          onClick={() => open(previous)}
        >
          <CaretRightIcon className="rotate-180" />
        </TooltipIconButton>
      )}
      {next && (
        <TooltipIconButton label={copy.diff.next} onClick={() => open(next)}>
          <CaretRightIcon />
        </TooltipIconButton>
      )}
      {canStage && change && (
        <Button
          variant="outline"
          size="sm"
          onClick={() => toggleStaged(change)}
        >
          {change.unstaged ? copy.diff.stage : copy.diff.unstage}
        </Button>
      )}
    </div>
  );
}
