import { toast } from "sonner";
import { create } from "zustand";

import { commands, events } from "@/bindings";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

import {
  applyEvent,
  emptyTranscript,
  type Transcript,
} from "./chat-transcript";

interface ChatState {
  // shortcut: lives only in memory, so a reload forgets it; persistence is the next stage.
  byWorktree: Record<string, Transcript | undefined>;
  send: (worktree: string, text: string) => Promise<void>;
  answer: (worktree: string, id: number, choice: string) => void;
  stop: (worktree: string) => void;
  startOver: (worktree: string) => void;
}

let listening: Promise<unknown> | null = null;

export const useChatStore = create<ChatState>((set, get) => {
  const update = (worktree: string, next: (state: Transcript) => Transcript) =>
    set(({ byWorktree }) => ({
      byWorktree: {
        ...byWorktree,
        [worktree]: next(byWorktree[worktree] ?? emptyTranscript),
      },
    }));

  const report = (title: string) => (error: unknown) =>
    toast.error(title, { description: errorMessage(error) });

  return {
    byWorktree: {},

    async send(worktree, text) {
      // Listening before the first send, so no piece of its answer is missed.
      listening ??= events.chatSessionEvent.listen(({ payload }) =>
        update(payload.worktree, (state) => applyEvent(state, payload.event)),
      );
      if (get().byWorktree[worktree]?.busy) return;
      update(worktree, ({ items }) => ({
        items: [
          ...items,
          { kind: "user", text },
          { kind: "turn", startedAt: Date.now() },
        ],
        busy: true,
      }));
      try {
        await listening;
        await unwrap(commands.chatSend(worktree, text));
      } catch (error) {
        update(worktree, (state) =>
          applyEvent(state, { type: "failed", message: errorMessage(error) }),
        );
        report(copy.chat.sendFailed)(error);
      }
    },

    answer(worktree, id, choice) {
      unwrap(commands.chatAnswer(worktree, id, choice))
        .then(() =>
          update(worktree, (state) => ({
            ...state,
            items: state.items.filter(
              (item) => item.kind !== "permission" || item.id !== id,
            ),
          })),
        )
        .catch(report(copy.chat.answerFailed));
    },

    stop(worktree) {
      unwrap(commands.chatCancel(worktree)).catch(report(copy.chat.stopFailed));
    },

    startOver(worktree) {
      unwrap(commands.chatClose(worktree))
        .then(() => update(worktree, () => emptyTranscript))
        .catch(report(copy.chat.stopFailed));
    },
  };
});
