import type { ChatEvent, PermissionChoice, ToolActivity } from "@/bindings";

export type ChatItem =
  | { kind: "user" | "assistant" | "thought" | "error"; text: string }
  | { kind: "notice"; text: "closed" }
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

/** The permission requests still waiting go once the turn can no longer use them. */
const settled = (items: ChatItem[]) =>
  items.filter((item) => item.kind !== "permission");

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
    ? [...items.slice(0, -1), { kind, text: last.text + text }]
    : [...items, { kind, text }];
}

export function applyEvent(state: Transcript, event: ChatEvent): Transcript {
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
      return { items: settled(items), busy: false };
    case "failed":
      return {
        items: [...settled(items), { kind: "error", text: event.message }],
        busy: false,
      };
    case "closed":
      return {
        items: [...settled(items), { kind: "notice", text: "closed" }],
        busy: false,
      };
  }
}
