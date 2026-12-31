import { toast } from "sonner";
import { create } from "zustand";

import {
  commands,
  events,
  type ChatAgent,
  type ChatEvent,
  type ChatMode,
  type ModelOption,
  type PromptImage,
} from "@/bindings";
import { useConfigStore } from "@/config/config-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { isMachineConnected } from "@/remote/machine-connection";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import { copy } from "@/ui-copy";
import { useWindowStore } from "@/windows/window-store";

import {
  applyEvent,
  emptyTranscript,
  restored,
  type Transcript,
} from "./chat-transcript";
import { announce, type Attention } from "./chat-attention";
import { resolveChoice, type ModelChoice } from "./chat-models";
import { eventBatch } from "./event-batch";

/** A conversation the user started. It runs in one worktree. */
export interface Chat {
  id: string;
  worktree: string;
  /** The first message, which names it. */
  title: string;
  /** Seconds, as terminal sessions have it. */
  startedAt: number;
}

/** A worker of a conversation. Its transcript is kept under its id, like a chat's. */
export interface Worker {
  parent: string;
  member: string;
  role: string;
  /** What it was told to do, in a line. */
  task: string;
  agent: ChatAgent;
  model: string | null;
}

export const CHAT_AGENTS = ["opencode", "claude", "codex"] as const;

export const toChatAgent = (name: string): ChatAgent =>
  CHAT_AGENTS.find((agent) => agent === name) ?? "opencode";

export interface Message {
  text: string;
  images: PromptImage[];
}

/** A message that starts with `/plan` only plans; any other follows the launch mode setting. */
const modeFor = (text: string): ChatMode =>
  /^\/plan(\s|$)/.test(text)
    ? "plan"
    : useConfigStore.getState().snapshot?.config.agents.launchMode === "manual"
      ? "ask"
      : "all";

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
  transcripts: Record<string, Transcript | undefined>;
  workers: Record<string, Worker | undefined>;
  stopWorker: (session: string) => void;
  /** Brings the saved conversations back, once the app is up. */
  load: () => Promise<void>;
  /** Puts a conversation on screen. */
  open: (chat: Pick<Chat, "id" | "worktree">) => void;
  /** Puts a new, empty conversation on screen. */
  fresh: (worktree: string) => void;
  close: (id: string) => void;
  /** Who answers in each conversation; OpenCode until the user picks. */
  agents: Record<string, ChatAgent | undefined>;
  choose: (key: string, agent: ChatAgent) => void;
  choices: Record<string, ModelChoice | undefined>;
  pick: (key: string, choice: ModelChoice) => void;
  /** What each agent offers where it runs, read once; keyed by `modelsKey`. */
  models: Partial<Record<string, ModelOption[]>>;
  loadModels: (agent: ChatAgent, worktree?: string) => Promise<ModelOption[]>;
  /** The last pick of each agent, which a new conversation starts with. */
  last: Partial<Record<ChatAgent, ModelChoice>>;
  /** Conversations that finished while not on screen. */
  unseen: Record<string, boolean | undefined>;
  send: (
    worktree: string,
    text: string,
    images?: PromptImage[],
  ) => Promise<void>;
  /** Messages waiting for the turn to end, per conversation. */
  queue: Record<string, Message[] | undefined>;
  unqueue: (id: string, index: number) => void;
  /** Messages for a machine that is not connected, kept on disk until it is. */
  pending: Record<string, Message[] | undefined>;
  unpend: (id: string, index: number) => void;
  answer: (id: string, permission: number, choice: string) => void;
  reply: (id: string, question: number, answers: string[][]) => void;
  stop: (id: string) => void;
}

let listening: Promise<unknown> | null = null;

const LAST_KEY = "lynx.chat.choice";

const MODELS_KEY = "lynx.chat.models";

/** Each list is read from its CLI once per run. */
const reading: Partial<Record<string, Promise<ModelOption[]>>> = {};

/** An SSH worktree has the CLIs of its host, so its own lists. */
export const modelsKey = (agent: ChatAgent, worktree?: string) =>
  worktree && isSshWorktreeKey(worktree) ? `${agent} ${worktree}` : agent;

const PENDING_KEY = "lynx.chat.pending";
const RETRY_MS = 5000;

type Pending = Record<
  string,
  { chat: Chat; agent?: ChatAgent; messages: Message[] } | undefined
>;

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

  const setQueue = (id: string, next: (waiting: Message[]) => Message[]) =>
    set(({ queue }) => ({
      queue: { ...queue, [id]: next(queue[id] ?? []) },
    }));

  // shortcut: images too large for localStorage are lost if the app closes while they wait.
  const setPending = (id: string, next: (waiting: Message[]) => Message[]) => {
    set(({ pending }) => ({
      pending: { ...pending, [id]: next(pending[id] ?? []) },
    }));
    const { pending, chats, agents } = get();
    remember(
      PENDING_KEY,
      Object.fromEntries(
        chats.flatMap((chat) => {
          const messages = pending[chat.id];
          return messages?.length
            ? [[chat.id, { chat, agent: agents[chat.id], messages }]]
            : [];
        }),
      ),
    );
  };

  let retry: ReturnType<typeof setTimeout> | undefined;
  let flushing = false;
  /** Sends what waited, one message a turn, to machines that answer again. */
  const flush = async () => {
    if (flushing) return;
    flushing = true;
    clearTimeout(retry);
    try {
      for (const chat of get().chats) {
        if (!get().pending[chat.id]?.length) continue;
        if (get().transcripts[chat.id]?.busy) continue;
        if (!(await isMachineConnected(chat.worktree, true))) continue;
        const [first, ...rest] = get().pending[chat.id] ?? [];
        if (!first) continue;
        // Taken out before it is sent, so it goes once.
        setPending(chat.id, () => rest);
        await deliver(chat.id, first, true);
      }
    } finally {
      flushing = false;
      if (Object.values(get().pending).some((waiting) => waiting?.length))
        retry = setTimeout(() => void flush(), RETRY_MS);
    }
  };

  /** Sends to a conversation that exists, or keeps it while the agent works or is out of reach. */
  const deliver = async (
    session: string,
    message: Message,
    reached = false,
  ) => {
    const { text, images } = message;
    const chat = get().chats.find((entry) => entry.id === session);
    if (!chat) return;
    if (
      !reached &&
      isSshWorktreeKey(chat.worktree) &&
      (get().pending[session]?.length ||
        !(await isMachineConnected(chat.worktree)))
    ) {
      setPending(session, (waiting) => [...waiting, message]);
      void flush();
      return;
    }
    if (get().transcripts[session]?.busy) {
      setQueue(session, (waiting) => [...waiting, message]);
      return;
    }
    update(session, ({ items }) => ({
      items: [
        ...items,
        { kind: "user", text, ...(images.length > 0 && { images }) },
        { kind: "turn", startedAt: Date.now() },
      ],
      busy: true,
    }));
    try {
      await listen();
      const agent = get().agents[session] ?? "opencode";
      const picked = resolveChoice(
        await get().loadModels(agent, chat.worktree),
        get().choices[session] ?? get().last[agent],
      );
      const choice = { ...picked, mode: modeFor(text) };
      // Kept, so a pick made elsewhere does not change this conversation.
      set(({ choices }) => ({
        choices: { ...choices, [session]: choice },
      }));
      await unwrap(
        commands.chatSend(session, chat.worktree, agent, choice, text, images),
      );
    } catch (error) {
      update(session, (state) =>
        applyEvent(state, { type: "failed", message: errorMessage(error) }),
      );
      report(copy.chat.sendFailed)(error);
    }
  };

  /** Says what a conversation needs of the person, unless it is in front of them. */
  const attention = (id: string, next: Attention) => {
    const chat = get().chats.find((entry) => entry.id === id);
    if (!chat) return;
    const { current, agents } = get();
    const shown = announce(chat, agents[id] ?? "opencode", next, {
      current: current[chat.worktree] === id,
    });
    if (next === "done" && !shown)
      set(({ unseen }) => ({ unseen: { ...unseen, [id]: true } }));
  };

  const heard = (session: string, event: ChatEvent) => {
    update(session, (state) => applyEvent(state, event));
    const worker = get().workers[session];
    if (worker) {
      // shortcut: a worker's question shows in its block, not in the Inbox.
      if (event.type === "permission" || event.type === "question") {
        attention(worker.parent, "needsYou");
      }
      return;
    }
    const [next, ...rest] = get().queue[session] ?? [];
    if (event.type === "turnEnded" && next !== undefined) {
      setQueue(session, () => rest);
      void deliver(session, next);
    } else if (event.type === "permission" || event.type === "question") {
      attention(session, "needsYou");
    } else if (
      event.type === "failed" ||
      (event.type === "turnEnded" && event.stopReason !== "cancelled")
    ) {
      attention(session, "done");
    }
  };
  const batch = eventBatch(heard);

  const listen = () =>
    (listening ??= Promise.all([
      events.chatWorkerStarted.listen(({ payload }) => {
        const { session, parent, member, role, text, at, model } = payload;
        const agent = toChatAgent(payload.agent);
        batch.flush();
        set(({ workers }) => ({
          workers: {
            ...workers,
            [session]: {
              parent,
              member,
              role,
              task: text.split("\n")[0] ?? "",
              agent,
              model,
            },
          },
        }));
        update(session, ({ items }) => ({
          items: [
            ...items,
            { kind: "user", text },
            { kind: "turn", startedAt: at ?? Date.now() },
          ],
          busy: true,
        }));
        update(parent, (state) => ({
          ...state,
          items: [...state.items, { kind: "worker", session }],
        }));
      }),
      events.chatSessionEvent.listen(({ payload }) => {
        batch.push(payload.session, payload.event);
      }),
      events.chatReport.listen(({ payload }) => {
        void deliver(payload.session, { text: payload.text, images: [] });
      }),
    ]));

  return {
    chats: [],
    current: {},
    transcripts: {},
    workers: {},
    agents: {},

    stopWorker(session) {
      const worker = get().workers[session];
      if (!worker) return;
      unwrap(commands.chatWorkerStop(worker.parent, worker.member)).catch(
        report(copy.chat.stopFailed),
      );
    },

    async load() {
      await listen();
      const records = await unwrap(commands.chatList());
      set(({ chats, agents, choices, transcripts }) => {
        const saved = records.filter(
          (record) => !chats.some((chat) => chat.id === record.id),
        );
        const byId = <T>(read: (record: (typeof saved)[number]) => T) =>
          Object.fromEntries(saved.map((record) => [record.id, read(record)]));
        const workers = Object.fromEntries(
          saved.flatMap((record) =>
            record.parent
              ? [
                  [
                    record.id,
                    {
                      parent: record.parent,
                      member: record.member ?? "",
                      role: record.role ?? "",
                      task: record.title,
                      agent: toChatAgent(record.agent),
                      model: record.model,
                    },
                  ],
                ]
              : [],
          ),
        );
        return {
          workers: { ...workers, ...get().workers },
          chats: [
            ...saved
              .filter((record) => !record.parent)
              .map(({ id, worktree, title, startedAt }) => ({
                id,
                worktree,
                title,
                startedAt,
              })),
            ...chats,
          ],
          agents: {
            ...byId((record): ChatAgent => toChatAgent(record.agent)),
            ...agents,
          },
          choices: {
            ...byId(({ model, effort, mode }) => ({ model, effort, mode })),
            ...choices,
          },
          transcripts: {
            ...byId((record) => restored(record.items)),
            ...transcripts,
          },
        };
      });
      // One window sends what was left, or it would go twice.
      if (useWindowStore.getState().label !== "main") return;
      for (const entry of Object.values(remembered<Pending>(PENDING_KEY))) {
        if (!entry) continue;
        const { chat, agent, messages } = entry;
        set(({ chats, agents, pending }) => ({
          chats: chats.some((known) => known.id === chat.id)
            ? chats
            : [...chats, chat],
          agents: { ...agents, [chat.id]: agents[chat.id] ?? agent },
          pending: { ...pending, [chat.id]: messages },
        }));
      }
      void flush();
    },

    open({ id, worktree }) {
      set(({ current, unseen }) => ({
        unseen: { ...unseen, [id]: false },
        current: { ...current, [worktree]: id },
      }));
    },

    fresh(worktree) {
      set(({ current }) => ({
        current: { ...current, [worktree]: undefined },
      }));
    },

    close(id) {
      setPending(id, () => []);
      unwrap(commands.chatClose(id))
        .then(() =>
          set(({ chats, current, workers }) => ({
            workers: Object.fromEntries(
              Object.entries(workers).filter(
                ([, worker]) => worker?.parent !== id,
              ),
            ),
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
    loadModels(agent, worktree) {
      const key = modelsKey(agent, worktree);
      reading[key] ??= unwrap(
        commands.chatModels(
          agent,
          worktree && isSshWorktreeKey(worktree) ? worktree : null,
        ),
      )
        .then((list) => {
          // Nothing listed keeps what was known, and asks again next time.
          if (list.length === 0) {
            delete reading[key];
            return get().models[key] ?? list;
          }
          const models = { ...get().models, [key]: list };
          set({ models });
          remember(MODELS_KEY, models);
          return list;
        })
        .catch((error: unknown) => {
          delete reading[key];
          report(copy.chat.sendFailed)(error);
          return get().models[key] ?? [];
        });
      // The last run's list answers at once, while the CLI is asked again.
      const known = get().models[key];
      return known ? Promise.resolve(known) : reading[key];
    },

    queue: {},
    pending: {},
    unpend(id, index) {
      setPending(id, (waiting) => waiting.filter((_, at) => at !== index));
    },
    unseen: {},
    unqueue(id, index) {
      setQueue(id, (waiting) => waiting.filter((_, at) => at !== index));
    },

    async send(worktree, text, images = []) {
      // Listening before the first send, so no piece of its answer is missed.
      await listen();
      let id = get().current[worktree];
      if (!id) {
        const draft = draftKey(worktree);
        id = crypto.randomUUID();
        const chat: Chat = {
          id,
          worktree,
          title: text.split("\n")[0] || copy.chat.imageTitle,
          startedAt: Math.floor(Date.now() / 1000),
        };
        set(({ chats, current, agents, choices }) => ({
          chats: [...chats, chat],
          current: { ...current, [worktree]: chat.id },
          agents: { ...agents, [chat.id]: agents[draft] },
          choices: { ...choices, [chat.id]: choices[draft] },
        }));
      }
      await deliver(id, { text, images });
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

    reply(id, question, answers) {
      unwrap(commands.chatReply(id, question, answers))
        .then(() =>
          update(id, (state) => ({
            ...state,
            items: state.items.filter(
              (item) => item.kind !== "question" || item.id !== question,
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
