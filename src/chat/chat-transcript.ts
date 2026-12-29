import type {
  ChatEvent,
  PermissionChoice,
  PromptImage,
  Question,
  ToolActivity,
} from "@/bindings";

export type ChatItem =
  | { kind: "user"; text: string; images?: PromptImage[] }
  | { kind: "assistant" | "error"; text: string }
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
    }
  | { kind: "question"; id: number; questions: Question[] };

export interface Transcript {
  items: ChatItem[];
  busy: boolean;
  /** Text streamed in the answer and the time it took; pauses for tools and permissions do not count. */
  stream?: { at: number; chars: number; ms: number };
}

export const emptyTranscript: Transcript = { items: [], busy: false };

/** Whether the item waits for the person, which only a running agent can hear. */
export const isAsking = (item: ChatItem) =>
  item.kind === "permission" || item.kind === "question";

/** When a turn ends, its clock stops and what still waited for the person goes. */
const settled = (items: ChatItem[], now: number) =>
  items
    .filter((item) => !isAsking(item))
    .map((item) =>
      item.kind === "turn" && item.endedAt === undefined
        ? { ...item, endedAt: now }
        : item,
    );

/**
 * A saved conversation on screen again. Its turn is over: whatever still ran died with the app, and
 * no one is left to answer a permission.
 */
export function restored(json: string): Transcript {
  let items: ChatItem[] = [];
  try {
    const saved: unknown = JSON.parse(json);
    if (Array.isArray(saved)) items = saved as ChatItem[];
  } catch {
    // An unreadable record still lists the conversation, empty.
  }
  return {
    busy: false,
    items: items
      .filter((item) => !isAsking(item))
      .map((item) =>
        item.kind === "turn" && item.endedAt === undefined
          ? { ...item, endedAt: item.startedAt }
          : item,
      ),
  };
}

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
    images: next.images?.length ? next.images : last.images,
  };
}

/** A longer silence than this is the agent doing something else than writing. */
const PAUSE_MS = 2000;

function streamed(state: Transcript, text: string, now: number) {
  const last = state.stream ?? { at: 0, chars: 0, ms: 0 };
  // The first piece after a pause only starts the clock: how long it took is unknown.
  const writing = now - last.at < PAUSE_MS;
  return {
    at: now,
    chars: last.chars + (writing ? text.length : 0),
    ms: last.ms + (writing ? now - last.at : 0),
  };
}

/**
 * Tokens per second of the answer. An estimate, four characters to a token, as neither protocol
 * counts them while writing; nothing until there is enough to measure.
 */
export function tokensPerSecond(stream: Transcript["stream"]) {
  if (!stream || stream.ms < 500) return null;
  return Math.round(stream.chars / 4 / (stream.ms / 1000));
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
    case "thought":
      return {
        ...state,
        items: withText(
          items,
          event.type === "message" ? "assistant" : "thought",
          event.text,
        ),
        stream: streamed(state, event.text, now),
      };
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
    case "question": {
      const { id, questions } = event;
      return {
        ...state,
        items: [...items, { kind: "question", id, questions }],
      };
    }
    case "turnEnded":
      return { ...state, items: settled(items, now), busy: false };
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
