import type {
  ChatEvent,
  ContextUsage,
  FileChange,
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
  /** In a channel: what follows is this bot's. */
  | { kind: "speaker"; bot: string }
  /** A private message between two bots, without its words; `bot` is this conversation's. */
  | { kind: "private"; bot: string; peer: string; sent: boolean }
  /** A worker the answer started; its own conversation holds what it did. */
  | { kind: "worker"; session: string }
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
  /** What the agent left running in the background, by description. */
  background?: string[];
  usage?: ContextUsage;
  /** Tokens in context at each change since the app opened. */
  usageHistory?: number[];
  /** Text streamed in the answer and the time it took; pauses for tools and permissions do not count. */
  stream?: { at: number; chars: number; ms: number };
}

export const emptyTranscript: Transcript = { items: [], busy: false };

/** Whether the item waits for the person, which only a running agent can hear. */
export const isAsking = (item: ChatItem) =>
  item.kind === "permission" || item.kind === "question";

/** What a conversation is at, counting what it left in the background and its workers. */
export function chatActivity(
  id: string,
  transcripts: Readonly<Record<string, Transcript | undefined>>,
  workers: Readonly<Record<string, { parent: string } | undefined>>,
): "needsYou" | "working" | null {
  const own = [
    transcripts[id],
    ...Object.entries(workers)
      .filter(([, worker]) => worker?.parent === id)
      .map(([session]) => transcripts[session]),
  ];
  if (own.some((entry) => entry?.items.some(isAsking))) return "needsYou";
  return own.some((entry) => entry?.busy || entry?.background?.length)
    ? "working"
    : null;
}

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

export interface ChangedFile {
  path: string;
  edits: FileChange[];
}

export type ChatRow =
  | Exclude<ChatItem, StepItem | { kind: "turn" | "worker" }>
  /** Heads an answer; `steps` is how many it has taken. */
  | (Extract<ChatItem, { kind: "turn" }> & { steps: number })
  /** Thoughts and tool calls with nothing said between them. */
  | { kind: "steps"; steps: StepItem[] }
  /** Workers started in one answer, drawn as one block. */
  | { kind: "workers"; sessions: string[] }
  /** Edits made with nothing said between them, where they happened. */
  | { kind: "changes"; files: ChangedFile[] };

/** The conversation in the order it happened, with steps taken in a row put together. */
export function chatRows(items: ChatItem[]): ChatRow[] {
  const rows: ChatRow[] = [];
  let turn: Extract<ChatRow, { kind: "turn" }> | undefined;
  for (const item of items) {
    const last = rows.at(-1);
    if (item.kind === "turn") {
      turn = { ...item, steps: 0 };
      rows.push(turn);
    } else if (item.kind === "thought" || item.kind === "tool") {
      if (turn) turn.steps += 1;
      // An edit that happened shows what it changed; until then it is a step like any other.
      if (
        item.kind === "tool" &&
        item.tool.status === "completed" &&
        item.tool.diffs.length > 0
      ) {
        const block = last?.kind === "changes" ? last : undefined;
        const files = block?.files ?? [];
        for (const diff of item.tool.diffs) {
          const file = files.find((entry) => entry.path === diff.path);
          if (file) file.edits = [...file.edits, diff];
          else files.push({ path: diff.path, edits: [diff] });
        }
        if (!block) rows.push({ kind: "changes", files });
      } else if (last?.kind === "steps") last.steps.push(item);
      else rows.push({ kind: "steps", steps: [item] });
    } else if (item.kind === "worker") {
      const block = [...rows]
        .reverse()
        .find((row) => ["workers", "user", "speaker"].includes(row.kind));
      if (block?.kind !== "workers") {
        rows.push({ kind: "workers", sessions: [item.session] });
      } else if (!block.sessions.includes(item.session)) {
        block.sessions.push(item.session);
      }
    } else {
      rows.push(item);
    }
  }
  return rows;
}

/** Starts the message that hands a worker's report to the agent. */
const REPORT_PREFIX = "Relatório do worker ";

/** Starts the note that hands a bot what another one wrote to it (`PRIVATE_NOTE` in Rust). */
const PRIVATE_PREFIX = "Mensagem privada de outro bot";

/** Whether the text is another bot's private words, which only their private conversation shows. */
export const isPrivateNote = (text: string) => text.startsWith(PRIVATE_PREFIX);

/**
 * The two bots of a private conversation's channel id, `dm.<a>.<b>`. `@<host>` after it means a
 * host keeps it; in one kept here, a bot of a host is `<bot>+<host>`.
 */
export function pairOf(channel: string): [string, string] | undefined {
  const [name, host] = channel.split("@");
  const [kind, first, second] = name.split(".");
  if (kind !== "dm" || !first || !second) return undefined;
  const on = host ? `@${host}` : "";
  const member = (part: string) => part.replace("+", "@") + on;
  return [member(first), member(second)];
}

/** The channel id of two bots' private conversation; bots of one host share their host's. */
export function pairId(bots: readonly [string, string]) {
  const [first, second] = bots.map((bot) => bot.split("@")[1]);
  const host = first === second ? first : undefined;
  const names = bots
    .map((bot) => (host ? bot.split("@")[0] : bot.replace("@", "+")))
    .sort();
  return `dm.${names.join(".")}${host ? `@${host}` : ""}`;
}

/** The rows drawn: the workers' block already shows what a report sent to the agent says. */
export const shownRows = (items: ChatItem[]) =>
  chatRows(items).filter(
    (row) =>
      !(
        row.kind === "user" &&
        (row.text.startsWith(REPORT_PREFIX) || isPrivateNote(row.text))
      ),
  );

/** Whether a tool of the current turn has not finished. */
export function isRunningTool({ items }: Transcript) {
  const since = items.map((item) => item.kind).lastIndexOf("user");
  return items
    .slice(since + 1)
    .some(
      (item) =>
        item.kind === "tool" &&
        item.tool.status !== "completed" &&
        item.tool.status !== "failed",
    );
}

/**
 * The message to send again when the last turn failed or was cut short: the conversation ends in an
 * error, in the agent leaving, or in a message nothing answered.
 */
export function retryable({ items, busy }: Transcript) {
  const last = items.at(-1);
  if (busy || !last || !["error", "notice", "turn", "user"].includes(last.kind))
    return undefined;
  return items
    .filter(
      (item): item is Extract<ChatItem, { kind: "user" }> =>
        item.kind === "user" && !isPrivateNote(item.text),
    )
    .at(-1);
}

/** The first line of a reply, without its markdown marks, for a one-line preview. */
export function plainLine(markdown: string) {
  const line = markdown.split("\n").find((text) => /[\p{L}\p{N}]/u.test(text));
  return (line ?? "")
    .replace(/^\s*(?:#+|>|[-*+]|\d+\.)\s+/, "")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\*\*|__|~~|`/g, "")
    .trim();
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

/** How many points of the context's growth are kept. */
const HISTORY = 30;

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
    case "speaker":
      return {
        ...state,
        items: [...items, { kind: "speaker", bot: event.bot }],
      };
    case "private": {
      const { bot, peer, sent } = event;
      return {
        ...state,
        items: [...items, { kind: "private", bot, peer, sent }],
      };
    }
    case "error":
      return {
        ...state,
        items: [...items, { kind: "error", text: event.text }],
      };
    case "turnStarted":
      return {
        ...state,
        items: [...items, { kind: "turn", startedAt: now }],
        busy: true,
      };
    case "usage": {
      const history = state.usageHistory ?? [];
      return {
        ...state,
        usage: event,
        usageHistory:
          history.at(-1) === event.used
            ? history
            : [...history, event.used].slice(-HISTORY),
      };
    }
    case "background":
      return { ...state, background: event.tasks };
    case "turnEnded":
      return { ...state, items: settled(items, now), busy: false };
    case "failed":
      return {
        ...state,
        items: [...settled(items, now), { kind: "error", text: event.message }],
        busy: false,
      };
    case "closed":
      return {
        usage: state.usage,
        usageHistory: state.usageHistory,
        items: [...settled(items, now), { kind: "notice", text: "closed" }],
        busy: false,
      };
  }
}
