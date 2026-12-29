import { toast } from "sonner";
import { create } from "zustand";

import {
  commands,
  events,
  type ChatAgent,
  type ChatChoice,
  type ModelOption,
} from "@/bindings";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

import {
  applyEvent,
  emptyTranscript,
  type Transcript,
} from "./chat-transcript";
import { resolveChoice } from "./chat-models";

interface ChatState {
  // shortcut: lives only in memory, so a reload forgets it; persistence is the next stage.
  byWorktree: Record<string, Transcript | undefined>;
  /** Who answers in each worktree; OpenCode until the user picks. */
  agents: Record<string, ChatAgent | undefined>;
  choose: (worktree: string, agent: ChatAgent) => void;
  choices: Record<string, ChatChoice | undefined>;
  pick: (worktree: string, choice: ChatChoice) => void;
  /** What each agent offers, read once. */
  models: Partial<Record<ChatAgent, ModelOption[]>>;
  loadModels: (agent: ChatAgent) => Promise<ModelOption[]>;
  /** The last pick of each agent, which a new conversation starts with. */
  last: Partial<Record<ChatAgent, ChatChoice>>;
  send: (worktree: string, text: string) => Promise<void>;
  answer: (worktree: string, id: number, choice: string) => void;
  stop: (worktree: string) => void;
  startOver: (worktree: string) => void;
}

let listening: Promise<unknown> | null = null;

const LAST_KEY = "lynx.chat.choice";

const MODELS_KEY = "lynx.chat.models";

/** Each agent's list is read from its CLI once per run. */
const reading: Partial<Record<ChatAgent, Promise<ModelOption[]>>> = {};

function remembered<T extends object>(key: string): T {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "{}") as T;
  } catch {
    return {} as T;
  }
}

function remember(key: string, value: object) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Not remembering is fine.
  }
}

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
    agents: {},

    choose(worktree, agent) {
      // A model belongs to its agent.
      set(({ agents, choices }) => ({
        agents: { ...agents, [worktree]: agent },
        choices: { ...choices, [worktree]: undefined },
      }));
    },

    choices: {},
    last: remembered(LAST_KEY),
    pick(worktree, choice) {
      const agent = get().agents[worktree] ?? "opencode";
      const last = { ...get().last, [agent]: choice };
      set(({ choices }) => ({
        last,
        choices: { ...choices, [worktree]: choice },
      }));
      remember(LAST_KEY, last);
    },

    models: remembered(MODELS_KEY),
    loadModels(agent) {
      reading[agent] ??= unwrap(commands.chatModels(agent))
        .then((list) => {
          // Nothing listed keeps what was known, and asks again next time.
          if (list.length === 0) {
            delete reading[agent];
            return get().models[agent] ?? list;
          }
          const models = { ...get().models, [agent]: list };
          set({ models });
          remember(MODELS_KEY, models);
          return list;
        })
        .catch((error: unknown) => {
          delete reading[agent];
          report(copy.chat.sendFailed)(error);
          return get().models[agent] ?? [];
        });
      // The last run's list answers at once, while the CLI is asked again.
      const known = get().models[agent];
      return known ? Promise.resolve(known) : reading[agent];
    },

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
        const agent = get().agents[worktree] ?? "opencode";
        const choice = resolveChoice(
          await get().loadModels(agent),
          get().choices[worktree] ?? get().last[agent],
        );
        // Kept, so a pick made elsewhere does not change this conversation.
        set(({ choices }) => ({
          choices: { ...choices, [worktree]: choice },
        }));
        await unwrap(commands.chatSend(worktree, agent, choice, text));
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
