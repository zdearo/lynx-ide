import type { ChatEvent, PermissionChoice, ToolActivity } from "@/bindings";

export type ChatItem =
  | { kind: "user" | "assistant" | "error"; text: string }
  | { kind: "thought"; text: string }
  | { kind: "notice"; text: "closed" }
  /** Heads the agent's answer to one message; `endedAt` is absent while it works. */
  | { kind: "turn"; startedAt: number; endedAt?: number }
  | { kind: "tool"; tool: ToolActivity }
  | {
      kind: "permission";
      id: number;
      tool: ToolActivity;
      choices: PermissionChoice[];
    };

export interface Transcript {
  items: ChatItem[];
  busy: boolean;
}

export const emptyTranscript: Transcript = { items: [], busy: false };

/** When a turn ends, its clock stops and the permissions still waiting go. */
const settled = (items: ChatItem[], now: number) =>
  items
    .filter((item) => item.kind !== "permission")
    .map((item) =>
      item.kind === "turn" && item.endedAt === undefined
        ? { ...item, endedAt: now }
        : item,
    );

export type StepItem = Extract<ChatItem, { kind: "thought" | "tool" }>;

export type ChatRow =
  | Exclude<ChatItem, StepItem | { kind: "turn" }>
  | (Extract<ChatItem, { kind: "turn" }> & { steps: StepItem[] });

/** The thoughts and tool calls of an answer go under its turn line, out of the conversation. */
export function chatRows(items: ChatItem[]): ChatRow[] {
  const rows: ChatRow[] = [];
  let steps: StepItem[] = [];
  for (const item of items) {
    if (item.kind === "turn") {
      steps = [];
      rows.push({ ...item, steps });
    } else if (item.kind === "thought" || item.kind === "tool") {
      steps.push(item);
    } else {
      rows.push(item);
    }
  }
  return rows;
}

export function workedFor(milliseconds: number) {
  const seconds = Math.max(0, Math.floor(milliseconds / 1000));
  return `${Math.floor(seconds / 60)}m ${seconds % 60}s`;
}

/** Absent fields of an update keep their last value. */
function merged(last: ToolActivity, next: ToolActivity): ToolActivity {
  return {
    id: last.id,
    title: next.title ?? last.title,
    kind: next.kind ?? last.kind,
    status: next.status ?? last.status,
    diffs: next.diffs.length ? next.diffs : last.diffs,
  };
}

function withText(
  items: ChatItem[],
  kind: "assistant" | "thought",
  text: string,
): ChatItem[] {
  const last = items.at(-1);
  return last?.kind === kind
    ? [...items.slice(0, -1), { ...last, text: last.text + text }]
    : [...items, { kind, text } as ChatItem];
}

export function applyEvent(
  state: Transcript,
  event: ChatEvent,
  now = Date.now(),
): Transcript {
  const { items } = state;
  switch (event.type) {
    case "message":
      return { ...state, items: withText(items, "assistant", event.text) };
    case "thought":
      return { ...state, items: withText(items, "thought", event.text) };
    case "tool": {
      const at = items.findIndex(
        (item) => item.kind === "tool" && item.tool.id === event.id,
      );
      const found = items[at];
      if (found?.kind !== "tool") {
        return { ...state, items: [...items, { kind: "tool", tool: event }] };
      }
      const next = [...items];
      next[at] = { kind: "tool", tool: merged(found.tool, event) };
      return { ...state, items: next };
    }
    case "permission": {
      const { id, tool, choices } = event;
      return {
        ...state,
        items: [...items, { kind: "permission", id, tool, choices }],
      };
    }
    case "turnEnded":
      return { items: settled(items, now), busy: false };
    case "failed":
      return {
        items: [...settled(items, now), { kind: "error", text: event.message }],
        busy: false,
      };
    case "closed":
      return {
        items: [...settled(items, now), { kind: "notice", text: "closed" }],
        busy: false,
      };
  }
}
