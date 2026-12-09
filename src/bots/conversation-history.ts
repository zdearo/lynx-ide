import type { ChatMessage } from "@/bindings";

const PAGE = 30;

/** Inclusive boundaries are stable as messages arrive. A null last ID follows the live end. */
export interface HistoryPage {
  first: string;
  last: string | null;
}

export function historyRange(
  messages: readonly ChatMessage[],
  page: HistoryPage | null,
) {
  const endIndex = page?.last
    ? messages.findIndex(({ id }) => id === page.last)
    : -1;
  const end = endIndex < 0 ? messages.length : endIndex + 1;
  const first = page ? messages.findIndex(({ id }) => id === page.first) : -1;
  return {
    start: first >= 0 && first < end ? first : Math.max(0, end - PAGE),
    end,
  };
}

export function aroundMessage(
  messages: readonly ChatMessage[],
  id: string,
): HistoryPage | null {
  const index = messages.findIndex((message) => message.id === id);
  if (index < 0) return null;
  // Restoring a reading anchor already in the tail must pin the start
  // immediately. Saved replies can arrive before its scroll event is delivered.
  if (index >= messages.length - PAGE) {
    return {
      first: messages[Math.max(0, messages.length - PAGE)].id,
      last: null,
    };
  }
  const first = Math.max(0, index - Math.floor(PAGE / 2));
  const last = first + PAGE - 1;
  return { first: messages[first].id, last: messages[last].id };
}

export function extendHistory(
  messages: readonly ChatMessage[],
  { start, end }: ReturnType<typeof historyRange>,
  direction: "older" | "newer",
): HistoryPage {
  const first = direction === "older" ? Math.max(0, start - PAGE) : start;
  const next =
    direction === "newer" ? Math.min(messages.length, end + PAGE) : end;
  return {
    first: messages[first].id,
    last: next === messages.length ? null : messages[next - 1].id,
  };
}

export interface ReadingPosition {
  id: string;
  offset: number;
}

// UI-only cache: no retained elements, transcript content, or disk writes.
const positions = new Map<string, ReadingPosition>();
export const savedReadingPosition = (thread: string) => positions.get(thread);
export function saveReadingPosition(
  thread: string,
  position: ReadingPosition | null,
) {
  positions.delete(thread);
  if (!position) return;
  positions.set(thread, position);
  if (positions.size > 64) {
    const oldest = positions.keys().next().value;
    if (oldest !== undefined) positions.delete(oldest);
  }
}
