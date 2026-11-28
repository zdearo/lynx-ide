import { toast } from "sonner";

import { useChangesViewStore } from "@/changes/changes-view-store";
import { useEditorStore } from "@/editor/editor-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import type { TurnFile } from "@/team/turn-changes";
import { opensInChanges } from "@/team/turn-changes";
import { copy } from "@/ui-copy";

/**
 * A path the backend keeps for a turn's file: relative to its worktree, with `/`, and never leaving it. Anything else
 * is refused before a file is opened, so a changed path cannot name a file outside the worktree it belongs to.
 */
export function isSafeRelativePath(path: string): boolean {
  if (path.length === 0 || path.length > 4096) return false;
  if (path.startsWith("/") || path.includes("\\") || path.includes("\0"))
    return false;
  if (/^[a-zA-Z]:/.test(path)) return false;
  return path
    .split("/")
    .every((part) => part !== "" && part !== "." && part !== "..");
}

/** The worktree a worker's turn changed: its own when it has one, the team's when it works there. */
export function reportWorktreeOf(member: {
  worktree: string;
  executionWorktree: string | null;
}): string {
  return member.executionWorktree ?? member.worktree;
}

/** Whether a message ends a turn, so the changes of that turn are kept with it. */
export function carriesTurnChanges(kind: string): boolean {
  return kind === "done" || kind === "failed" || kind === "noReport";
}

/**
 * Opens a changed file in Changes, in its own worktree: the worktree is selected first, so the file shows even when the
 * focus was on another one. Only a file that still differs opens; a deleted or committed one stays as text.
 */
export function openTurnChange(worktree: string, file: TurnFile): void {
  if (!opensInChanges(file.kind) || !isSafeRelativePath(file.path)) return;
  if (file.originalPath !== null && !isSafeRelativePath(file.originalPath))
    return;
  useWorkspaceStore.getState().selectWorktree(worktree);
  useChangesViewStore.getState().setView("changes");
  void useEditorStore
    .getState()
    .open(worktree, file.path, {
      preview: false,
      view: "diff",
      originalPath: file.originalPath,
    })
    .catch(() => toast.error(copy.team.turnChanges.openFailed));
}
