/**
 * What a worker's turn changed, as the backend keeps it on the report that ended the turn. Only paths and kinds: no
 * content. The contract mirrors `changes::turn_changes`; it is not wired to a command yet.
 */
export type TurnChangeKind =
  "added" | "modified" | "staged" | "deleted" | "committed" | "reverted";

export interface TurnFile {
  /** Relative to the worktree, with `/`. */
  path: string;
  originalPath: string | null;
  kind: TurnChangeKind;
}

export interface TurnChanges {
  startedAt: number;
  endedAt: number;
  /** The worktree is shared with other people: these are changes seen during the turn, not necessarily its worker's. */
  shared: boolean;
  /** Some files were not listed because the list was cut. */
  truncated: boolean;
  files: TurnFile[];
}

/**
 * Whether a file can open in Changes: only a file that still differs from HEAD is listed there. A committed, reverted or
 * deleted file is shown as text, so nothing opens to an empty view.
 */
export function opensInChanges(kind: TurnChangeKind): boolean {
  return kind === "added" || kind === "modified" || kind === "staged";
}

/** How many files the turn changed in each kind, for the summary line. */
export function countTurnKinds(
  files: readonly TurnFile[],
): Record<TurnChangeKind, number> {
  const counts: Record<TurnChangeKind, number> = {
    added: 0,
    modified: 0,
    staged: 0,
    deleted: 0,
    committed: 0,
    reverted: 0,
  };
  for (const file of files) counts[file.kind] += 1;
  return counts;
}
