import remarkParse from "remark-parse";
import { unified } from "unified";

/** What the reply is now: still being written, finished, or cut short (stopped or interrupted). */
export type ReplyState = "streaming" | "complete" | "cut";

export type ReplyPart =
  /** Plain Markdown, exactly as the bot wrote it. */
  | { kind: "markdown"; text: string }
  /** A closed `lynx-ui` block, its JSON as written, ready for the spec parser. */
  | { kind: "ui"; raw: string }
  /** A `lynx-ui` block that cannot be shown: the reply was cut short, or the block never closed. */
  | { kind: "cut" }
  | { kind: "building" }
  | { kind: "progress"; text: string };

const parser = unified().use(remarkParse);

/** An opening fence: three or more backticks or tildes, at most three spaces in. */
const OPENING_FENCE = /^ {0,3}(`{3,}|~{3,})/;
/** A closing fence: an opening fence with nothing after it. */
const CLOSING_FENCE = /^ {0,3}(`{3,}|~{3,})\s*$/;
/** Candidate line only; the Markdown parser still decides which fences are real and at the root. */
const FENCE_LINE = /^[\t \uFEFF]*(?:```|~~~)[^\r\n]*/gm;

function mightContainDirectiveFence(text: string): boolean {
  const couldNameDirective = (line: string) =>
    line.includes("lynx-") || line.includes("\\") || line.includes("&");
  if (!couldNameDirective(text)) return false;
  // CommonMark decodes character references and backslash escapes in the
  // info string. Keep those candidates even if they don't literally say lynx-.
  for (const [line] of text.matchAll(FENCE_LINE)) {
    if (couldNameDirective(line)) return true;
  }
  return false;
}

/**
 * Splits a bot's reply into its Markdown and its `lynx-ui` blocks. Only a fence at the root of the
 * Markdown counts. While a reply streams, closed UI blocks are ready to show; an open one holds
 * its JSON back. A progress block contains a short summary written for the user.
 */
export function replyParts(text: string, state: ReplyState): ReplyPart[] {
  // The Markdown renderer will parse ordinary replies itself. Don't build a
  // second Markdown tree just to find out there's nothing to extract.
  if (!mightContainDirectiveFence(text)) {
    return text.trim() === "" ? [] : [{ kind: "markdown", text }];
  }
  const parts: ReplyPart[] = [];
  let from = 0;

  const markdown = (end: number) => {
    const slice = text.slice(from, end);
    if (slice.trim() !== "") parts.push({ kind: "markdown", text: slice });
  };

  for (const node of parser.parse(text).children) {
    if (node.type !== "code" || node.meta) continue;
    if (node.lang !== "lynx-ui" && node.lang !== "lynx-progress") continue;
    const start = node.position?.start.offset;
    const end = node.position?.end.offset;
    if (start === undefined || end === undefined) continue;

    markdown(start);
    const closed = isClosed(text.slice(start, end));
    if (node.lang === "lynx-progress") {
      const summary = (closed ? node.value : withoutPartialFence(node.value))
        .trim()
        .slice(0, 600);
      if (summary) parts.push({ kind: "progress", text: summary });
    } else if (closed && state !== "cut") {
      parts.push({ kind: "ui", raw: node.value });
    } else {
      parts.push({ kind: state === "streaming" ? "building" : "cut" });
    }
    from = end;
  }
  markdown(text.length);
  return parts;
}

/**
 * A fence is closed only by a line of the same character as its opening, at least as long. Anything
 * else runs to the end of the reply, so a block cut short is not taken for a finished one.
 */
function isClosed(source: string): boolean {
  const lines = source.split("\n");
  const open = OPENING_FENCE.exec(lines[0]);
  const close = CLOSING_FENCE.exec(lines[lines.length - 1]);
  if (lines.length < 2 || !open || !close) return false;
  const opening = open[1];
  const closing = close[1];
  return closing[0] === opening[0] && closing.length >= opening.length;
}

/** A stream can end in the middle of writing the closing delimiter. */
function withoutPartialFence(value: string): string {
  return value.replace(/\n[ \t]*(?:`+|~+)[ \t]*$/, "");
}

/**
 * A `lynx-ui` or `lynx-progress` block at the root of the reply, by its offsets. It is one step of the
 * drawing, not a run of letters: its JSON never shows. An open block runs to the end of the text.
 */
export interface AtomicSpan {
  start: number;
  end: number;
  open: boolean;
}

export function atomicSpans(text: string): AtomicSpan[] {
  if (!mightContainDirectiveFence(text)) return [];
  const spans: AtomicSpan[] = [];
  for (const node of parser.parse(text).children) {
    if (node.type !== "code" || node.meta) continue;
    if (node.lang !== "lynx-ui" && node.lang !== "lynx-progress") continue;
    const start = node.position?.start.offset;
    const end = node.position?.end.offset;
    if (start === undefined || end === undefined) continue;
    spans.push({ start, end, open: !isClosed(text.slice(start, end)) });
  }
  return spans;
}
