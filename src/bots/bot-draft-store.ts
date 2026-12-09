import { useCallback, useSyncExternalStore } from "react";

const MAX_DRAFTS = 64;
const MAX_CACHED_CHARACTERS = 256_000;

type DraftListener = () => void;

/**
 * A private, in-memory cache shared by different views of a conversation.
 * Keep a bounded set of recent drafts; never truncate the one being edited.
 */
export function createBotDraftCache(
  maxDrafts = MAX_DRAFTS,
  maxCharacters = MAX_CACHED_CHARACTERS,
) {
  const drafts = new Map<string, string>();
  const listeners = new Map<string, Set<DraftListener>>();
  let characters = 0;

  const read = (thread: string) => drafts.get(thread) ?? "";
  const remove = (thread: string) => {
    characters -= read(thread).length;
    drafts.delete(thread);
  };
  const notify = (thread: string) =>
    listeners.get(thread)?.forEach((fn) => fn());
  const write = (thread: string, text: string) => {
    if (read(thread) === text) return;
    remove(thread);
    if (text !== "") {
      drafts.set(thread, text);
      characters += text.length;
    }
    const evicted: string[] = [];
    while (
      drafts.size > Math.max(1, maxDrafts) ||
      (drafts.size > 1 && characters > maxCharacters)
    ) {
      const oldest = drafts.keys().next().value;
      if (oldest === undefined) break;
      remove(oldest);
      evicted.push(oldest);
    }
    notify(thread);
    evicted.forEach(notify);
  };

  return {
    read,
    write,
    /** A later edit (including one made in another view) isn't the submitted value. */
    clearIfUnchanged(thread: string, submitted: string) {
      if (read(thread) === submitted) write(thread, "");
    },
    subscribe(thread: string, listener: DraftListener) {
      const subscribers = listeners.get(thread) ?? new Set<DraftListener>();
      subscribers.add(listener);
      listeners.set(thread, subscribers);
      return () => {
        subscribers.delete(listener);
        if (subscribers.size === 0) listeners.delete(thread);
      };
    },
  };
}

export const botDrafts = createBotDraftCache();

export function useBotDraft(thread: string): string {
  const subscribe = useCallback(
    (notify: DraftListener) => botDrafts.subscribe(thread, notify),
    [thread],
  );
  const getDraft = useCallback(() => botDrafts.read(thread), [thread]);
  return useSyncExternalStore(subscribe, getDraft, getDraft);
}
