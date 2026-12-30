import type { ChangedFile, ChatRow } from "./chat-transcript";

/** How many turns are drawn at first, and how many more each time the top is reached. */
export const TURNS_PER_PAGE = 20;

/** The row each turn begins at: the message that asked for it, or its head when nobody did. */
export const turnStarts = (rows: ChatRow[]) =>
  rows.flatMap((row, index) =>
    row.kind !== "turn"
      ? []
      : [rows[index - 1]?.kind === "user" ? index - 1 : index],
  );

/** The same thing, or a list or a changed file rebuilt around the same things. */
function same(one: unknown, other: unknown): boolean {
  if (one === other) return true;
  if (Array.isArray(one) && Array.isArray(other))
    return (
      one.length === other.length &&
      one.every((entry, index) => same(entry, other[index]))
    );
  if (isChanged(one) && isChanged(other))
    return one.path === other.path && same(one.edits, other.edits);
  return false;
}

const isChanged = (value: unknown): value is ChangedFile =>
  typeof value === "object" && value !== null && "edits" in value;

/** Whether a row draws the same: what it lists is rebuilt each time. */
export function sameRow(a: ChatRow, b: ChatRow) {
  const keys = Object.keys(a) as (keyof ChatRow)[];
  return (
    keys.length === Object.keys(b).length &&
    keys.every((key) => same(a[key], b[key]))
  );
}
