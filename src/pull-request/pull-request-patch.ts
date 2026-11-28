/** One line of a unified patch, with its line numbers on each side. */
export type PatchRow =
  | { kind: "hunk"; text: string }
  | { kind: "note"; text: string }
  | {
      kind: "add" | "del" | "context";
      oldLine: number | null;
      newLine: number | null;
      text: string;
    };

const HUNK = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/;

/**
 * Numbers the lines of a unified patch on both sides. A line that is no code, such as
 * "\ No newline at end of file", stays in the list as a note with no numbers.
 */
export function parsePatch(patch: string): PatchRow[] {
  const lines = patch.split("\n");
  // A patch that ends in a newline leaves an empty last piece, which is not a line of it.
  if (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();

  const rows: PatchRow[] = [];
  let oldLine = 0;
  let newLine = 0;
  let inHunk = false;
  for (const line of lines) {
    const hunk = HUNK.exec(line);
    if (hunk) {
      oldLine = Number(hunk[1]);
      newLine = Number(hunk[2]);
      inHunk = true;
      rows.push({ kind: "hunk", text: line });
    } else if (!inHunk || line.startsWith("\\")) {
      rows.push({ kind: "note", text: line });
    } else if (line.startsWith("+")) {
      rows.push({
        kind: "add",
        oldLine: null,
        newLine: newLine++,
        text: line.slice(1),
      });
    } else if (line.startsWith("-")) {
      rows.push({
        kind: "del",
        oldLine: oldLine++,
        newLine: null,
        text: line.slice(1),
      });
    } else {
      // A context line starts with a space; some tools write an empty one without it.
      rows.push({
        kind: "context",
        oldLine: oldLine++,
        newLine: newLine++,
        text: line.slice(1),
      });
    }
  }
  return rows;
}
