export type DiffLine = {
  kind: "same" | "added" | "removed";
  text: string;
};

/// Above this many line pairs the diff is not computed: the work grows with both sides.
const MAX_CELLS = 2_000_000;

/// A line diff of two texts, in reading order. Both texts are split on newlines; a line either stays, goes
/// away, or is new. Long texts are shown as the old text removed and the new one added.
// shortcut: beyond MAX_CELLS the diff is not minimal, to bound the work; upgrade when long drafts need one.
export function lineDiff(before: string, after: string): DiffLine[] {
  const a = before.split("\n");
  const b = after.split("\n");
  if (a.length * b.length > MAX_CELLS) {
    return [
      ...a.map((text): DiffLine => ({ kind: "removed", text })),
      ...b.map((text): DiffLine => ({ kind: "added", text })),
    ];
  }

  // lengths[i][j]: the longest common run of a[i..] and b[j..], stored flat.
  const width = b.length + 1;
  const lengths = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      lengths[i * width + j] =
        a[i] === b[j]
          ? lengths[(i + 1) * width + j + 1] + 1
          : Math.max(lengths[(i + 1) * width + j], lengths[i * width + j + 1]);
    }
  }

  const lines: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      lines.push({ kind: "same", text: a[i] });
      i++;
      j++;
    } else if (lengths[(i + 1) * width + j] >= lengths[i * width + j + 1]) {
      lines.push({ kind: "removed", text: a[i] });
      i++;
    } else {
      lines.push({ kind: "added", text: b[j] });
      j++;
    }
  }
  for (; i < a.length; i++) lines.push({ kind: "removed", text: a[i] });
  for (; j < b.length; j++) lines.push({ kind: "added", text: b[j] });
  return lines;
}
