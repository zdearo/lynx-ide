import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import { unified } from "unified";

const markdown = unified().use(remarkParse).use(remarkGfm);

function normalizedTree(source: string): string {
  return JSON.stringify(
    markdown.parse(source),
    (key: string, value: unknown) =>
      key === "position" || key === "spread" ? undefined : value,
  );
}

/** Switch to source instead of silently dropping syntax the visual schema cannot round-trip. */
export function preservesNoteMarkdown(
  source: string,
  rendered: string,
): boolean {
  return (
    source === rendered || normalizedTree(source) === normalizedTree(rendered)
  );
}
