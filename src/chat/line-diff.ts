export interface DiffLine {
  kind: "same" | "add" | "del";
  text: string;
}

/** Past this many line pairs the two sides are shown whole, not compared. */
const MAX_CELLS = 1_000_000;

const linesOf = (text: string) =>
  text === "" ? [] : text.replace(/\n$/, "").split("\n");

/** The lines of an edit, in order: what left, what came and what stayed. */
export function diffLines(oldText: string, newText: string): DiffLine[] {
  const a = linesOf(oldText);
  const b = linesOf(newText);
  const line = (kind: DiffLine["kind"]) => (text: string) => ({ kind, text });
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (
    end < a.length - start &&
    end < b.length - start &&
    a[a.length - 1 - end] === b[b.length - 1 - end]
  )
    end++;
  const del = a.slice(start, a.length - end);
  const add = b.slice(start, b.length - end);
  return [
    ...a.slice(0, start).map(line("same")),
    ...middle(del, add),
    ...a.slice(a.length - end).map(line("same")),
  ];
}

/** The longest common subsequence between what differs. */
function middle(a: string[], b: string[]): DiffLine[] {
  if (a.length * b.length > MAX_CELLS)
    return [
      ...a.map((text) => ({ kind: "del" as const, text })),
      ...b.map((text) => ({ kind: "add" as const, text })),
    ];
  const width = b.length + 1;
  const common = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      common[i * width + j] =
        a[i] === b[j]
          ? common[(i + 1) * width + j + 1]! + 1
          : Math.max(common[(i + 1) * width + j]!, common[i * width + j + 1]!);
  const lines: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      lines.push({ kind: "same", text: a[i]! });
      i++;
      j++;
    } else if (
      j >= b.length ||
      (i < a.length &&
        common[(i + 1) * width + j]! >= common[i * width + j + 1]!)
    ) {
      lines.push({ kind: "del", text: a[i++]! });
    } else {
      lines.push({ kind: "add", text: b[j++]! });
    }
  }
  return lines;
}
