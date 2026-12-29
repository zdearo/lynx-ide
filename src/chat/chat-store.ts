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
  restored,
  type Transcript,
} from "./chat-transcript";
import { resolveChoice } from "./chat-models";

/** A conversation the user started. It runs in one worktree. */
export interface Chat {
  id: string;
  worktree: string;
  /** The first message, which names it. */
  title: string;
  /** Seconds, as terminal sessions have it. */
  startedAt: number;
}

/** What the composer's picks hang on before the first message makes the conversation. */
const draftKey = (worktree: string) => `draft:${worktree}`;

export const chatKey = (
  state: { current: Record<string, string | undefined> },
  worktree: string,
) => state.current[worktree] ?? draftKey(worktree);

interface ChatState {
  chats: Chat[];
  /** The conversation on screen in each worktree; none while a new one is being written. */
  current: Record<string, string | undefined>;
  /** A terminal session on screen in the worktree, in place of its conversation. */
  terminal: Record<string, string | undefined>;
  transcripts: Record<string, Transcript | undefined>;
  /** Brings the saved conversations back, once the app is up. */
  load: () => Promise<void>;
  /** Puts a conversation on screen. */
  open: (chat: Chat) => void;
  openTerminal: (worktree: string, sessionId: string) => void;
  /** Puts a new, empty conversation on screen. */
  fresh: (worktree: string) => void;
  close: (id: string) => void;
  /** Who answers in each conversation; OpenCode until the user picks. */
  agents: Record<string, ChatAgent | undefined>;
  choose: (key: string, agent: ChatAgent) => void;
  choices: Record<string, ChatChoice | undefined>;
  pick: (key: string, choice: ChatChoice) => void;
  /** What each agent offers, read once. */
  models: Partial<Record<ChatAgent, ModelOption[]>>;
  loadModels: (agent: ChatAgent) => Promise<ModelOption[]>;
  /** The last pick of each agent, which a new conversation starts with. */
  last: Partial<Record<ChatAgent, ChatChoice>>;
  send: (worktree: string, text: string) => Promise<void>;
  answer: (id: string, permission: number, choice: string) => void;
  stop: (id: string) => void;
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
  const update = (id: string, next: (state: Transcript) => Transcript) =>
    set(({ transcripts }) => ({
      transcripts: {
        ...transcripts,
        [id]: next(transcripts[id] ?? emptyTranscript),
      },
    }));

  const report = (title: string) => (error: unknown) =>
    toast.error(title, { description: errorMessage(error) });

  const listen = () =>
    (listening ??= events.chatSessionEvent.listen(({ payload }) => {
      update(payload.session, (state) => applyEvent(state, payload.event));
      // Not on each piece of text: what matters is kept by the time the turn ends.
      if (!["message", "thought"].includes(payload.event.type))
        save(payload.session);
    }));

  const save = (id: string) => {
    const { chats, agents, choices, transcripts } = get();
    const chat = chats.find((entry) => entry.id === id);
    if (!chat) return;
    unwrap(
      commands.chatSave({
        ...chat,
        agent: agents[id] ?? "opencode",
        model: choices[id]?.model ?? null,
        effort: choices[id]?.effort ?? null,
        items: JSON.stringify(transcripts[id]?.items ?? []),
      }),
    ).catch(report(copy.chat.saveFailed));
  };

  return {
    chats: [],
    current: {},
    terminal: {},
    transcripts: {},
    agents: {},

    async load() {
      await listen();
      const records = await unwrap(commands.chatList());
      set(({ chats, agents, choices, transcripts }) => {
        const saved = records.filter(
          (record) => !chats.some((chat) => chat.id === record.id),
        );
        const byId = <T>(read: (record: (typeof saved)[number]) => T) =>
          Object.fromEntries(saved.map((record) => [record.id, read(record)]));
        return {
          chats: [
            ...saved.map(({ id, worktree, title, startedAt }) => ({
              id,
              worktree,
              title,
              startedAt,
            })),
            ...chats,
          ],
          agents: {
            ...byId((record): ChatAgent =>
              record.agent === "claude" ? "claude" : "opencode",
            ),
            ...agents,
          },
          choices: {
            ...byId(({ model, effort }) => ({ model, effort })),
            ...choices,
          },
          transcripts: {
            ...byId((record) => restored(record.items)),
            ...transcripts,
          },
        };
      });
    },

    open({ id, worktree }) {
      set(({ current, terminal }) => ({
        current: { ...current, [worktree]: id },
        terminal: { ...terminal, [worktree]: undefined },
      }));
    },

    openTerminal(worktree, sessionId) {
      set(({ terminal }) => ({
        terminal: { ...terminal, [worktree]: sessionId },
      }));
    },

    fresh(worktree) {
      set(({ current, terminal }) => ({
        current: { ...current, [worktree]: undefined },
        terminal: { ...terminal, [worktree]: undefined },
      }));
    },

    close(id) {
      unwrap(commands.chatClose(id))
        .then(() =>
          set(({ chats, current }) => ({
            chats: chats.filter((chat) => chat.id !== id),
            current: Object.fromEntries(
              Object.entries(current).filter(([, open]) => open !== id),
            ),
          })),
        )
        .catch(report(copy.chat.stopFailed));
    },

    choose(key, agent) {
      // A model belongs to its agent.
      set(({ agents, choices }) => ({
        agents: { ...agents, [key]: agent },
        choices: { ...choices, [key]: undefined },
      }));
    },

    choices: {},
    last: remembered(LAST_KEY),
    pick(key, choice) {
      const agent = get().agents[key] ?? "opencode";
      const last = { ...get().last, [agent]: choice };
      set(({ choices }) => ({
        last,
        choices: { ...choices, [key]: choice },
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
      const listened = listen();
      let id = get().current[worktree];
      if (!id) {
        const draft = draftKey(worktree);
        id = crypto.randomUUID();
        const chat: Chat = {
          id,
          worktree,
          title: text.split("\n")[0],
          startedAt: Math.floor(Date.now() / 1000),
        };
        set(({ chats, current, agents, choices }) => ({
          chats: [...chats, chat],
          current: { ...current, [worktree]: chat.id },
          agents: { ...agents, [chat.id]: agents[draft] },
          choices: { ...choices, [chat.id]: choices[draft] },
        }));
      }
      const session = id;
      if (get().transcripts[session]?.busy) return;
      update(session, ({ items }) => ({
        items: [
          ...items,
          { kind: "user", text },
          { kind: "turn", startedAt: Date.now() },
        ],
        busy: true,
      }));
      try {
        await listened;
        const agent = get().agents[session] ?? "opencode";
        const choice = resolveChoice(
          await get().loadModels(agent),
          get().choices[session] ?? get().last[agent],
        );
        // Kept, so a pick made elsewhere does not change this conversation.
        set(({ choices }) => ({
          choices: { ...choices, [session]: choice },
        }));
        // Kept before the answer, so closing the app now does not lose the message.
        save(session);
        await unwrap(commands.chatSend(session, worktree, agent, choice, text));
      } catch (error) {
        update(session, (state) =>
          applyEvent(state, { type: "failed", message: errorMessage(error) }),
        );
        report(copy.chat.sendFailed)(error);
      }
    },

    answer(id, permission, choice) {
      unwrap(commands.chatAnswer(id, permission, choice))
        .then(() =>
          update(id, (state) => ({
            ...state,
            items: state.items.filter(
              (item) => item.kind !== "permission" || item.id !== permission,
            ),
          })),
        )
        .catch(report(copy.chat.answerFailed));
    },

    stop(id) {
      unwrap(commands.chatCancel(id)).catch(report(copy.chat.stopFailed));
    },
  };
});
