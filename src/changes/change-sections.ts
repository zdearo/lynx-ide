import type {
  ChangeKind,
  ChangedFile,
  DiffSource,
  LineCounts,
} from "@/bindings";

export type ChangeSectionId = "conflicts" | "staged" | "changes" | "untracked";

export const diffSourceBySection = {
  conflicts: { kind: "head" },
  staged: { kind: "staged" },
  changes: { kind: "unstaged" },
  untracked: { kind: "unstaged" },
} as const satisfies Record<ChangeSectionId, DiffSource>;

export interface ChangeEntry {
  file: ChangedFile;
  /** The change this row shows: the staged one in "staged", the unstaged one elsewhere. */
  kind: ChangeKind;
  /** Lines added and removed on this side of the file, when git could count them. */
  lines: LineCounts | null;
}

export interface ChangeSection {
  id: ChangeSectionId;
  entries: ChangeEntry[];
}

/** Commits are blocked by conflicts, so show those first, then staged files and the rest. */
const ORDER: readonly ChangeSectionId[] = [
  "conflicts",
  "staged",
  "changes",
  "untracked",
];

/** A file with both a staged and an unstaged change is in both sections, as in Git. */
export function changeSections(files: readonly ChangedFile[]): ChangeSection[] {
  const sections = new Map<ChangeSectionId, ChangeEntry[]>(
    ORDER.map((id) => [id, []]),
  );
  for (const file of files) {
    if (file.unstaged === "conflicted") {
      sections
        .get("conflicts")
        ?.push({ file, kind: "conflicted", lines: file.unstagedLines });
      continue;
    }
    if (file.staged) {
      sections
        .get("staged")
        ?.push({ file, kind: file.staged, lines: file.stagedLines });
    }
    if (file.unstaged === "untracked") {
      sections
        .get("untracked")
        ?.push({ file, kind: "untracked", lines: file.unstagedLines });
    } else if (file.unstaged) {
      sections
        .get("changes")
        ?.push({ file, kind: file.unstaged, lines: file.unstagedLines });
    }
  }
  return ORDER.map((id) => ({ id, entries: sections.get(id) ?? [] })).filter(
    (section) => section.entries.length > 0,
  );
}

/** The changed file one step from `path` in list order, or null at either end. */
export function adjacentChange(
  files: readonly ChangedFile[],
  path: string,
  step: 1 | -1,
): ChangedFile | null {
  // A file in both sections is listed twice; it counts once, where it first shows.
  const seen = new Map<string, ChangedFile>();
  for (const section of changeSections(files)) {
    for (const { file } of section.entries) {
      if (!seen.has(file.path)) seen.set(file.path, file);
    }
  }
  const ordered = [...seen.values()];
  const index = ordered.findIndex((file) => file.path === path);
  return index < 0 ? null : (ordered[index + step] ?? null);
}

/** The one-letter mark of a change, as in `git status --short`. */
export function changeLetter(kind: ChangeKind): string {
  switch (kind) {
    case "added":
      return "A";
    case "modified":
      return "M";
    case "deleted":
      return "D";
    case "renamed":
      return "R";
    case "copied":
      return "C";
    case "typeChanged":
      return "T";
    case "untracked":
      return "U";
    case "conflicted":
      return "!";
  }
}

/** The colour family of a change: something new, something that moved, or something gone. */
export type ChangeTone = "added" | "modified" | "removed";

export function changeTone(kind: ChangeKind): ChangeTone {
  switch (kind) {
    case "added":
    case "untracked":
    case "copied":
      return "added";
    case "deleted":
    case "conflicted":
      return "removed";
    case "modified":
    case "renamed":
    case "typeChanged":
      return "modified";
  }
}
