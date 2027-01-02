import type { ReactNode } from "react";
import { toast } from "sonner";
import { create } from "zustand";

import {
  commands,
  events,
  type ChatAgent,
  type ChatEvent,
  type ChatMode,
  type ChatRecord,
  type ModelOption,
  type PromptImage,
  type QueuedMessage,
} from "@/bindings";
import { useConfigStore } from "@/config/config-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { isMachineConnected } from "@/remote/machine-connection";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { useWindowStore } from "@/windows/window-store";

import {
  pairId,
  pairOf,
  applyEvent,
  emptyTranscript,
  type Transcript,
} from "./chat-transcript";
import {
  newestPage,
  olderPage,
  wholeHistory,
  type History,
} from "./chat-history";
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
  /** Seconds, when something was last said. */
  updatedAt?: number;
  /** Put away: kept, but listed only by the search. */
  archived?: boolean;
}

/** A worker of a conversation. Its transcript is kept under its id, like a chat's. */
export interface Worker {
  /** The conversation whose screen shows it. */
  parent: string;
  /** The session that started it, when that is not the conversation shown: a channel member's. */
  owner?: string;
  member: string;
  role: string;
  /** What it was told to do, in a line. */
  task: string;
  agent: ChatAgent;
  model: string | null;
  /** The folder it works in. */
  worktree?: string;
  /** Seconds. */
  startedAt: number;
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

/** The workers among saved conversations, by their session. */
const workersOf = (records: ChatRecord[]): Record<string, Worker> =>
  Object.fromEntries(
    records.flatMap((record) =>
      record.parent
        ? [
            [
              record.id,
              {
                parent: shownIn(record.parent),
                ...(shownIn(record.parent) !== record.parent && {
                  owner: record.parent,
                }),
                member: record.member ?? "",
                role: record.role ?? "",
                task: record.title,
                agent: toChatAgent(record.agent),
                model: record.model,
                worktree: record.worktree,
                startedAt: record.startedAt,
              },
            ],
          ]
        : [],
    ),
  );

/** What the composer's picks hang on before the first message makes the conversation. */
const draftKey = (worktree: string) => `draft:${worktree}`;

/** A bot's conversation, `bot:<bot>:<thread>`, is no session of any worktree. */
export const botOfChat = (id: string) =>
  id.startsWith("bot:") ? id.split(":")[1] : undefined;

/** A channel's conversation, `channel:<id>`, is no session of any worktree either. */
export const channelOfChat = (id: string) =>
  id.startsWith("channel:") ? id.slice("channel:".length) : undefined;

/** Where what happens in a session shows: a channel member's session shows in its channel. */
export const shownIn = (session: string) => {
  const channel = /^bot:[^:]+:ch-(.+)$/.exec(session)?.[1];
  return channel ? `channel:${channel}` : session;
};

/** What the bots' side knows of a conversation's bot; it sets these, so the chat does not import it. */
export const botHost = {
  /** For what draws a bot's name or face: told when the bots change, and what they are. */
  subscribe: (listener: () => void): (() => void) => (void listener, () => {}),
  bots: (): unknown => null,
  name: (bot: string) => bot,
  /** The bot's face, small. */
  face: (bot: string): ReactNode => void bot,
  channelName: (channel: string) => channel,
  /** Something was said in one of its conversations. */
  changed: (bot: string): void => void bot,
};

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
  /** Of each conversation read or born in this window; a saved one has none until it is shown. */
  history: Record<string, History | undefined>;
  /** Reads the newest page of a saved conversation, once. */
  read: (id: string) => Promise<void>;
  /** Puts the page above what is shown. */
  readEarlier: (id: string) => Promise<void>;
  stopWorker: (session: string) => void;
  /** Brings the saved conversations back, once the app is up. */
  load: () => Promise<void>;
  /** Puts a conversation on screen. */
  open: (chat: Pick<Chat, "id" | "worktree">) => void;
  /** Puts a new, empty conversation on screen. */
  fresh: (worktree: string) => void;
  /** Put on screen since the app started and not closed: the sidebar keeps them. Not saved. */
  opened: Record<string, boolean | undefined>;
  /** Takes a conversation out of the sidebar. Nothing is stopped or put away. */
  dismiss: (id: string) => void;
  /** Puts a conversation away, ending its process. */
  archive: (id: string) => void;
  restore: (id: string) => void;
  /** Deletes it for good. */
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
  queue: Record<string, QueuedMessage[] | undefined>;
  unqueue: (id: string, message: number) => void;
  /** Messages for a machine that is not connected, kept on disk until it is. */
  pending: Record<string, Message[] | undefined>;
  unpend: (id: string, index: number) => void;
  answer: (id: string, permission: number, choice: string) => void;
  reply: (id: string, question: number, answers: string[][]) => void;
  stop: (id: string) => void;
  /** Reads a bot's conversation, which the backend first brings into the chat. */
  openBot: (bot: string, thread: string) => Promise<void>;
  openChannel: (channel: string) => Promise<void>;
  sendTo: (id: string, text: string, images?: PromptImage[]) => Promise<void>;
  /** The bot's conversation on screen, if any. */
  shownBot: string | undefined;
  showBot: (id: string | undefined) => void;
  /** Drops what is known of the conversations whose id begins with `prefix`. */
  forget: (prefix: string) => void;
  /** Two bots' private conversation on screen, over the conversation it was opened from. */
  privateChat?: { pair: string; over: string };
  openPrivate: (over: string, bots: [string, string]) => void;
  /** A worker's conversation over a bot's or a channel's, where the person writes to it. */
  openWorker: (over: string, session: string) => void;
  closePrivate: () => void;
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

  const markArchived = (id: string, archived: boolean) =>
    set(({ chats }) => ({
      chats: chats.map((chat) =>
        chat.id === id ? { ...chat, archived } : chat,
      ),
    }));

  const touch = (id: string) => {
    if (!get().chats.some((chat) => chat.id === id)) return;
    const updatedAt = Math.floor(Date.now() / 1000);
    set(({ chats }) => ({
      chats: chats.map((chat) =>
        chat.id === id ? { ...chat, updatedAt } : chat,
      ),
    }));
  };

  const offScreen = (current: ChatState["current"], id: string) =>
    Object.fromEntries(
      Object.entries(current).filter(([, open]) => open !== id),
    );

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

  /** Hands a message to the backend, which sends it now or when the conversation is free. */
  const deliver = async (
    session: string,
    message: Message,
    reached = false,
  ) => {
    const { text, images } = message;
    // A bot's and a channel's agent and model are not picked here.
    const bot = botOfChat(session) ?? channelOfChat(session);
    const chat = get().chats.find((entry) => entry.id === session);
    const worker = get().workers[session];
    if (!chat && !bot && !worker) return;
    if (
      !reached &&
      chat &&
      isSshWorktreeKey(chat.worktree) &&
      (get().pending[session]?.length ||
        !(await isMachineConnected(chat.worktree)))
    ) {
      setPending(session, (waiting) => [...waiting, message]);
      void flush();
      return;
    }
    try {
      await listen();
      let agent: ChatAgent = "claude";
      // A bot's model is its profile's, and it asks for nothing on its own.
      let choice = {
        model: null as string | null,
        effort: null as string | null,
        mode: modeFor(text) === "plan" ? "plan" : ("all" as ChatMode),
      };
      if (!bot) {
        agent = get().agents[session] ?? "opencode";
        const picked = resolveChoice(
          await get().loadModels(agent, chat?.worktree),
          get().choices[session] ?? get().last[agent],
        );
        // A bot's worker is as autonomous as the bot.
        const autonomous =
          worker && (botOfChat(worker.parent) || channelOfChat(worker.parent));
        choice = { ...picked, mode: autonomous ? "all" : modeFor(text) };
        // Kept, so a pick made elsewhere does not change this conversation.
        set(({ choices }) => ({
          choices: { ...choices, [session]: choice },
        }));
      }
      await unwrap(
        commands.chatSend(
          session,
          chat?.worktree ?? worker?.worktree ?? "",
          agent,
          choice,
          text,
          images,
        ),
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
    const bot = botOfChat(id);
    const channel = channelOfChat(id);
    let seen: boolean;
    if (bot || channel) {
      const name = bot
        ? botHost.name(bot)
        : `#${botHost.channelName(channel!)}`;
      seen = announce(name, copy.bots.title, next, get().shownBot === id);
    } else {
      const chat = get().chats.find((entry) => entry.id === id);
      if (!chat) return;
      const { current, agents } = get();
      seen = announce(
        copy.chat.agents[agents[id] ?? "opencode"],
        chat.worktree.split(/[/\\]/).pop() ?? chat.worktree,
        next,
        useWorkspaceStore.getState().selectedWorktreePath === chat.worktree &&
          current[chat.worktree] === id,
      );
    }
    if (next === "done" && !seen)
      set(({ unseen }) => ({ unseen: { ...unseen, [id]: true } }));
  };

  const heard = (session: string, event: ChatEvent) => {
    update(session, (state) => applyEvent(state, event));
    const worker = get().workers[session];
    if (worker) {
      if (event.type === "permission" || event.type === "question") {
        attention(worker.parent, "needsYou");
      }
      return;
    }
    if (event.type === "turnEnded" || event.type === "failed") touch(session);
    const bot = botOfChat(session);
    if (bot && (event.type === "turnEnded" || event.type === "failed"))
      botHost.changed(bot);
    // Something else is about to be sent, so the conversation is not done.
    if (event.type === "turnEnded" && get().queue[session]?.length) return;
    if (event.type === "permission" || event.type === "question") {
      attention(session, "needsYou");
    } else if (pairOf(channelOfChat(session) ?? "")) {
      // Two bots talking to each other leaves nothing for the person to look at.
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
      // An automated run started a conversation: list it, so what it asks reaches the Inbox.
      events.chatStarted.listen(() => void get().load()),
      events.chatWorkerStarted.listen(({ payload }) => {
        const { session, parent, member, role, text, at, model, worktree } =
          payload;
        const agent = toChatAgent(payload.agent);
        const shown = shownIn(parent);
        batch.flush();
        // A new worker has nothing saved; a restored one is read when shown.
        if (!get().workers[session])
          set(({ history }) => ({
            history: { ...history, [session]: wholeHistory },
          }));
        set(({ workers, agents, choices }) => ({
          agents: { ...agents, [session]: agent },
          // Talking to it keeps the model it was started with.
          choices: {
            ...choices,
            [session]: { model, effort: null, mode: "all" },
          },
          workers: {
            ...workers,
            [session]: {
              parent: shown,
              ...(shown !== parent && { owner: parent }),
              member,
              role,
              task: text.split("\n")[0] ?? "",
              agent,
              model,
              worktree,
              startedAt: Math.floor((at ?? Date.now()) / 1000),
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
        update(shown, (state) => ({
          ...state,
          items: [...state.items, { kind: "worker", session }],
        }));
      }),
      // A host's conversation that missed events is read again from the start, its workers with it.
      events.remoteChatReset.listen(({ payload: { session } }) => {
        batch.flush();
        const gone = [
          session,
          ...Object.entries(get().workers).flatMap(([id, worker]) =>
            worker?.parent === session ? [id] : [],
          ),
        ];
        const cleared = Object.fromEntries(gone.map((id) => [id, undefined]));
        set(({ transcripts, history }) => ({
          transcripts: { ...transcripts, ...cleared },
          history: { ...history, ...cleared },
        }));
        void get().read(session);
      }),
      // Who a host's conversation put to work, sent along when it is read.
      events.remoteChatWorkers.listen(({ payload }) => {
        const known = workersOf(payload.workers);
        set(({ workers, agents, choices }) => ({
          workers: { ...workers, ...known },
          agents: {
            ...agents,
            ...Object.fromEntries(
              Object.entries(known).map(([id, worker]) => [id, worker.agent]),
            ),
          },
          choices: {
            ...Object.fromEntries(
              payload.workers.map(({ id, model, effort }) => [
                id,
                { model, effort, mode: "all" as const },
              ]),
            ),
            ...choices,
          },
        }));
      }),
      events.chatSessionEvent.listen(({ payload }) => {
        batch.push(payload.session, payload.event);
      }),
      events.chatQueueEvent.listen(({ payload }) => {
        const { session, queue, sent } = payload;
        set(({ queue: queued }) => ({
          queue: { ...queued, [session]: queue },
        }));
        if (!sent) return;
        touch(session);
        // Something said in it, as a worker's report, brings it back.
        if (get().chats.some((chat) => chat.id === session && chat.archived))
          markArchived(session, false);
        const bot = botOfChat(session);
        if (bot) botHost.changed(bot);
        const { text, images } = sent;
        update(session, ({ items }) => ({
          items: [
            ...items,
            { kind: "user", text, ...(images.length > 0 && { images }) },
            { kind: "turn", startedAt: Date.now() },
          ],
          busy: true,
        }));
      }),
    ]));

  return {
    chats: [],
    current: {},
    transcripts: {},
    workers: {},
    agents: {},
    history: {},

    async read(id) {
      const saved =
        botOfChat(id) ??
        channelOfChat(id) ??
        get().workers[id] ??
        get().chats.some((chat) => chat.id === id);
      if (!saved || get().history[id]) return;
      const keep = (history: History | undefined) =>
        set((state) => ({ history: { ...state.history, [id]: history } }));
      keep({ ...wholeHistory, loading: true });
      try {
        const page = await unwrap(commands.chatHistory(id, null));
        set(({ transcripts, history }) => ({
          transcripts: {
            ...transcripts,
            [id]: newestPage(page.items, transcripts[id]),
          },
          history: {
            ...history,
            [id]: { ...wholeHistory, before: page.before },
          },
        }));
      } catch (error) {
        // Forgotten, so opening it again asks again.
        keep(undefined);
        report(copy.chat.readFailed)(error);
      }
    },

    async readEarlier(id) {
      const history = get().history[id];
      if (history?.before == null || history.loading) return;
      set((state) => ({
        history: { ...state.history, [id]: { ...history, loading: true } },
      }));
      try {
        const page = await unwrap(commands.chatHistory(id, history.before));
        set(({ transcripts, history: all }) => {
          const next = olderPage(
            page.items,
            page.before,
            transcripts[id] ?? emptyTranscript,
            history,
          );
          return {
            transcripts: { ...transcripts, [id]: next.transcript },
            history: { ...all, [id]: next.history },
          };
        });
      } catch (error) {
        set((state) => ({ history: { ...state.history, [id]: history } }));
        report(copy.chat.readFailed)(error);
      }
    },

    stopWorker(session) {
      const worker = get().workers[session];
      if (!worker) return;
      unwrap(
        commands.chatWorkerStop(worker.owner ?? worker.parent, worker.member),
      ).catch(report(copy.chat.stopFailed));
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
        const workers = workersOf(saved);
        return {
          queue: {
            ...byId((record) => record.queue),
            ...get().queue,
          },
          workers: { ...workers, ...get().workers },
          // The items come later, on open; how full the context was is known now.
          transcripts: {
            ...Object.fromEntries(
              saved.flatMap((record) =>
                record.usage
                  ? [[record.id, { ...emptyTranscript, usage: record.usage }]]
                  : [],
              ),
            ),
            ...transcripts,
          },
          chats: [
            ...saved
              .filter((record) => !record.parent)
              .map(
                ({ id, worktree, title, startedAt, updatedAt, archived }) => ({
                  id,
                  worktree,
                  title,
                  startedAt,
                  updatedAt,
                  archived,
                }),
              ),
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
      if (get().chats.some((chat) => chat.id === id && chat.archived))
        get().restore(id);
      void get().read(id);
      set(({ current, unseen, opened }) => ({
        opened: { ...opened, [id]: true },
        unseen: { ...unseen, [id]: false },
        current: { ...current, [worktree]: id },
      }));
    },

    fresh(worktree) {
      set(({ current }) => ({
        current: { ...current, [worktree]: undefined },
      }));
    },

    opened: {},
    dismiss(id) {
      set(({ current, unseen, opened }) => ({
        current: offScreen(current, id),
        opened: { ...opened, [id]: false },
        unseen: { ...unseen, [id]: false },
      }));
    },

    archive(id) {
      unwrap(commands.chatArchive(id, true))
        .then(() => {
          markArchived(id, true);
          // Read again from what was saved: what was live ended with the process.
          const without = <T>(all: Record<string, T>) => {
            const rest = { ...all };
            delete rest[id];
            return rest;
          };
          set(({ current, transcripts, history, unseen }) => ({
            current: offScreen(current, id),
            transcripts: without(transcripts),
            history: without(history),
            unseen: without(unseen),
          }));
        })
        .catch(report(copy.chat.stopFailed));
    },

    restore(id) {
      markArchived(id, false);
      void unwrap(commands.chatArchive(id, false)).catch((error: unknown) => {
        markArchived(id, true);
        report(copy.chat.readFailed)(error);
      });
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
            current: offScreen(current, id),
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
    unqueue(id, message) {
      void unwrap(commands.chatUnqueue(id, message)).catch(
        report(copy.chat.sendFailed),
      );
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
        set(({ chats, current, agents, choices, opened }) => ({
          opened: { ...opened, [chat.id]: true },
          chats: [...chats, chat],
          history: { ...get().history, [chat.id]: wholeHistory },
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

    async openBot(bot, thread) {
      const id = `bot:${bot}:${thread}`;
      await listen();
      try {
        const waiting = await unwrap(commands.botsOpenChat(bot, thread));
        // A host's queue (`<bot>@<host>`) comes with its history and its events.
        if (!bot.includes("@"))
          set(({ queue }) => ({ queue: { ...queue, [id]: waiting } }));
      } catch (error) {
        report(copy.chat.readFailed)(error);
        return;
      }
      await get().read(id);
    },

    async openChannel(channel) {
      const id = `channel:${channel}`;
      await listen();
      try {
        const waiting = await unwrap(commands.channelsOpenChat(channel));
        // A host's queue comes with its history and its events.
        if (!channel.includes("@"))
          set(({ queue }) => ({ queue: { ...queue, [id]: waiting } }));
      } catch (error) {
        report(copy.chat.readFailed)(error);
        return;
      }
      await get().read(id);
    },

    async sendTo(id, text, images = []) {
      await listen();
      await deliver(id, { text, images });
    },

    openPrivate(over, bots) {
      set({ privateChat: { pair: pairId(bots), over } });
    },
    openWorker(over, session) {
      set({ privateChat: { pair: session, over } });
    },
    closePrivate() {
      set({ privateChat: undefined });
    },

    shownBot: undefined,
    showBot(id) {
      set(({ unseen }) => ({
        shownBot: id,
        unseen: id ? { ...unseen, [id]: false } : unseen,
      }));
    },

    forget(prefix) {
      const without = <T>(all: Record<string, T>) =>
        Object.fromEntries(
          Object.entries(all).filter(([id]) =>
            // Only a prefix that ends in ":" names a family: #dev is not #devops.
            prefix.endsWith(":") ? !id.startsWith(prefix) : id !== prefix,
          ),
        );
      set(({ transcripts, history, queue, unseen }) => ({
        transcripts: without(transcripts),
        history: without(history),
        queue: without(queue),
        unseen: without(unseen),
      }));
    },
  };
});
