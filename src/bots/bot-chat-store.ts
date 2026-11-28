import { create } from "zustand";

import { commands, type ChatMessage, type TurnRecord } from "@/bindings";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";

/** The store key of one thread of a bot. Keys keep bots and channels apart even when their ids match. */
export const botThread = (bot: string, thread: string) =>
  `bot:${bot}:${thread}`;
/** The store key of a channel. */
export const channelThread = (id: string) => `channel:${id}`;

const isChannel = (thread: string) => thread.startsWith("channel:");
const idOf = (thread: string) => thread.slice(thread.indexOf(":") + 1);
/** The bot and the thread of a bot's key, or null for a channel's. */
const botAndThread = (key: string): { bot: string; thread: string } | null => {
  const [kind, bot, thread] = key.split(":");
  return kind === "bot" && bot && thread ? { bot, thread } : null;
};

/** A new turn's id. The message it sends takes the same id once the backend saves it. */
export const newTurnId = (): string => crypto.randomUUID();

/** Where a channel's answer stands. `author` is the member writing, `waiting` the ones after it. */
export interface AnswerStatus {
  phase: string;
  author: string | null;
  waiting: string[];
}

/** One conversation, as the chat screen holds it. */
export interface Thread {
  /** Null until the conversation has been loaded once. */
  messages: ChatMessage[] | null;
  /** The bot's turns that are not finished: queued, running, or interrupted, oldest first. */
  turns: TurnRecord[];
  /** Someone is writing here: a request from this screen, a turn that runs, or a wake's reply. */
  thinking: boolean;
  /** The reply's text so far, and the bot writing it. In a channel one bot writes at a time. */
  streaming: string;
  streamingAuthor: string | null;
  /** A channel's answer status. Null in a bot's own chat, and before the first status arrives. */
  status: AnswerStatus | null;
  /** Requests from this screen whose answer is not finished yet. */
  requests: number;
}

interface ChatState {
  threads: Record<string, Thread>;
  /** Throws when the conversation cannot be read; the screen says so. */
  load: (thread: string) => Promise<void>;
  /** Sends a message. In a thread that is answering, the message waits in its queue and returns at once. */
  send: (thread: string, text: string) => Promise<void>;
  /** Parar e enviar: stops the turn being answered, then sends the message behind the queue or now. */
  stopAndSend: (thread: string, text: string) => Promise<void>;
  /** Stops the answer being written. A bot's turn is stopped by its id, so another turn is never stopped. */
  stop: (thread: string) => Promise<void>;
  /** Takes a queued message out of the queue, before its turn starts. Throws when it already started. */
  cancelQueued: (thread: string, turn: string) => Promise<void>;
  /** Asks again for an interrupted turn, on purpose. Throws when it was not interrupted. */
  retry: (thread: string, turn: string) => Promise<void>;
  /** Sends the queued messages of a thread that is free, as after the app was reopened. */
  runQueue: (thread: string) => Promise<void>;
  /** A bot's turns changed: the turns and the conversation are read again. */
  turnsChanged: (thread: string) => Promise<void>;
  /** Approves or denies a bot's request. Approving wakes the bot to go on. */
  decideAccess: (
    thread: string,
    bot: string,
    messageId: string,
    approve: boolean,
  ) => Promise<void>;
  /** A piece of a reply arrived. Pieces that come after the reply is complete are dropped. */
  delta: (thread: string, author: string, piece: string) => void;
  /** A channel's answer changed status. */
  status: (thread: string, status: AnswerStatus) => void;
  /** A message was saved to a conversation, so it is shown as soon as it exists. */
  added: (thread: string, message: ChatMessage) => void;
  /** Drops a conversation from memory, once its bot or thread is deleted. */
  forget: (thread: string) => void;
  /** Drops every conversation of a bot from memory, once the bot is deleted. */
  forgetBot: (bot: string) => void;
}

const NO_THREAD: Thread = {
  messages: null,
  turns: [],
  thinking: false,
  streaming: "",
  streamingAuthor: null,
  status: null,
  requests: 0,
};

export function threadOf(state: ChatState, thread: string): Thread {
  return state.threads[thread] ?? NO_THREAD;
}

/** The turn being answered in a thread, if the thread lists one. */
export function runningTurnOf(thread: Thread): string | null {
  return (
    thread.turns.find((turn) => turn.state === "running")?.question.id ?? null
  );
}

/** Whether a thread is writing an answer right now. */
export function isWriting(thread: Thread): boolean {
  return (
    thread.thinking || thread.requests > 0 || runningTurnOf(thread) !== null
  );
}

/** The state of the turn a message asks, when that turn is not finished. */
export function turnStateOf(
  thread: Thread,
  messageId: string,
): TurnRecord["state"] | null {
  return (
    thread.turns.find((turn) => turn.question.id === messageId)?.state ?? null
  );
}

/** The queued turns, oldest first: messages waiting for their turn, shown outside the conversation. */
export function queuedOf(thread: Thread): TurnRecord[] {
  return thread.turns.filter((turn) => turn.state === "queued");
}

/** How many replies a bot has saved in a thread. */
const botRepliesOf = (thread: Thread): number =>
  (thread.messages ?? []).filter((message) => message.author === "bot").length;

/** Whether a bot is answering in any of its threads. It answers in one at a time. */
export function botAnswering(state: ChatState, bot: string): boolean {
  const prefix = `bot:${bot}:`;
  return Object.entries(state.threads).some(
    ([key, thread]) => key.startsWith(prefix) && isWriting(thread),
  );
}

// Messages shown before the backend has saved them get a local id, until the next load.
let localId = 0;

const nowSeconds = () => Math.floor(Date.now() / 1000);

export const useBotChatStore = create<ChatState>((set, get) => {
  const patch = (thread: string, change: Partial<Thread>) =>
    set((state) => ({
      threads: {
        ...state.threads,
        [thread]: { ...threadOf(state, thread), ...change },
      },
    }));

  const add = (
    thread: string,
    author: ChatMessage["author"],
    text: string,
    id?: string,
  ) => {
    if (id === undefined) localId += 1;
    const message: ChatMessage = {
      id: id ?? `local-${localId}`,
      author,
      text,
      at: nowSeconds(),
      speaker: null,
    };
    const messages = threadOf(get(), thread).messages ?? [];
    patch(thread, { messages: [...messages, message] });
  };

  /** A turn that waits behind the answer being written: listed with the queue until its turn starts. */
  const queue = (thread: string, turn: string, text: string) => {
    const queued: TurnRecord = {
      question: {
        id: turn,
        author: "user",
        text,
        at: nowSeconds(),
        speaker: null,
      },
      state: "queued",
    };
    patch(thread, { turns: [...threadOf(get(), thread).turns, queued] });
  };

  /** The turns of a bot's thread, read again. */
  const reloadTurns = async (thread: string) => {
    const key = botAndThread(thread);
    if (!key) return;
    patch(thread, {
      turns: await unwrap(commands.botsTurns(key.bot, key.thread)),
    });
  };

  /** Once no request from this screen is left and no turn runs, the thread stops writing. */
  const settleWriting = (thread: string) => {
    const current = threadOf(get(), thread);
    if (current.requests === 0 && runningTurnOf(current) === null) {
      patch(thread, {
        thinking: false,
        streaming: "",
        streamingAuthor: null,
        status: null,
      });
    }
  };

  /**
   * One answer asked from this screen: the thread writes until it is finished, then its conversation and
   * turns are read again. A request that only queued a message keeps the writing of the answer before it.
   */
  const answer = async (thread: string, call: () => Promise<unknown>) => {
    const before = threadOf(get(), thread);
    const writingBefore = isWriting(before);
    patch(thread, {
      requests: before.requests + 1,
      thinking: true,
      ...(writingBefore
        ? {}
        : { streaming: "", streamingAuthor: null, status: null }),
    });
    try {
      await call();
    } finally {
      patch(thread, { requests: threadOf(get(), thread).requests - 1 });
      // The screen keeps what it shows when the reread fails; the next turn change reads again.
      await get()
        .load(thread)
        .catch(() => undefined);
      settleWriting(thread);
    }
  };

  /** Shows a message the person sent, then runs its request. A failed request leaves an error line. */
  const submit = async (
    thread: string,
    turn: string,
    text: string,
    call: () => Promise<unknown>,
  ) => {
    // Shown as a message when the thread is free, and as a queued turn while it answers.
    if (isWriting(threadOf(get(), thread))) queue(thread, turn, text);
    else add(thread, "user", text, `local-${turn}`);
    try {
      await answer(thread, call);
    } catch (error) {
      add(thread, "error", errorMessage(error));
    }
  };

  return {
    threads: {},

    async load(thread) {
      const key = botAndThread(thread);
      const [loaded, turns] = await Promise.all([
        unwrap(
          isChannel(thread)
            ? commands.channelsConversation(idOf(thread))
            : commands.botsConversation(key?.bot ?? "", key?.thread ?? ""),
        ),
        key
          ? unwrap(commands.botsTurns(key.bot, key.thread))
          : Promise.resolve<TurnRecord[]>([]),
      ]);
      // Messages that arrived while the list was loading are kept, after the loaded ones. A local message
      // (shown before the backend saved it) is never kept: its saved copy is already in `loaded`.
      const current = threadOf(get(), thread).messages ?? [];
      const extra = current.filter(
        (message) =>
          !message.id.startsWith("local-") &&
          !loaded.some((saved) => saved.id === message.id),
      );
      patch(thread, { messages: [...loaded, ...extra], turns });
    },

    async send(thread, text) {
      const key = botAndThread(thread);
      if (!key) {
        // A channel answers one message at a time, and shows each message as it happens, through events.
        if (threadOf(get(), thread).thinking) return;
        const sent = text.trim();
        patch(thread, {
          thinking: true,
          streaming: "",
          streamingAuthor: null,
          status: null,
        });
        try {
          await unwrap(commands.channelsChat(idOf(thread), sent));
        } catch (error) {
          add(thread, "error", errorMessage(error));
        } finally {
          patch(thread, {
            thinking: false,
            streaming: "",
            streamingAuthor: null,
            status: null,
          });
        }
        return;
      }
      const sent = text.trim();
      if (!sent) return;
      const turn = newTurnId();
      await submit(thread, turn, sent, () =>
        unwrap(commands.botsQueueSend(key.bot, key.thread, turn, sent)),
      );
    },

    async stopAndSend(thread, text) {
      const key = botAndThread(thread);
      const sent = text.trim();
      if (!key || !sent) return;
      const turn = newTurnId();
      // The turn being answered is named, so the backend stops only that one.
      const stopTurn = runningTurnOf(threadOf(get(), thread));
      await submit(thread, turn, sent, () =>
        unwrap(
          commands.botsStopAndSend(key.bot, key.thread, stopTurn, turn, sent),
        ),
      );
    },

    async stop(thread) {
      const key = botAndThread(thread);
      if (!key) {
        await unwrap(commands.channelsStop(idOf(thread)));
        return;
      }
      const turn = runningTurnOf(threadOf(get(), thread));
      await unwrap(
        turn
          ? commands.botsStopTurn(key.bot, key.thread, turn)
          : commands.botsStop(key.bot, key.thread),
      );
    },

    async cancelQueued(thread, turn) {
      const key = botAndThread(thread);
      if (!key) return;
      try {
        await unwrap(commands.botsQueueCancel(key.bot, key.thread, turn));
      } finally {
        await reloadTurns(thread).catch(() => undefined);
      }
    },

    async retry(thread, turn) {
      const key = botAndThread(thread);
      if (!key) return;
      await answer(thread, () =>
        unwrap(commands.botsRetry(key.bot, key.thread, turn)),
      );
    },

    async runQueue(thread) {
      const key = botAndThread(thread);
      if (!key) return;
      await answer(thread, () =>
        unwrap(commands.botsQueueRun(key.bot, key.thread)),
      );
    },

    async turnsChanged(thread) {
      if (!botAndThread(thread)) return;
      const replies = botRepliesOf(threadOf(get(), thread));
      await get().load(thread);
      // A reply that was saved ends the text that streamed for it, so the next turn's reply starts afresh.
      if (botRepliesOf(threadOf(get(), thread)) > replies) {
        patch(thread, { streaming: "", streamingAuthor: null });
      }
      settleWriting(thread);
    },

    async decideAccess(thread, bot, messageId, approve) {
      const id = botAndThread(thread)?.thread ?? "";
      if (!approve) {
        try {
          await unwrap(commands.botsDenyAccess(bot, id, messageId));
        } finally {
          await get().load(thread);
        }
        return;
      }
      if (threadOf(get(), thread).thinking) return;
      // Approving wakes the bot, so its answer streams in like any other reply.
      patch(thread, {
        thinking: true,
        streaming: "",
        streamingAuthor: null,
        status: null,
      });
      try {
        await unwrap(commands.botsApproveAccess(bot, id, messageId));
      } finally {
        patch(thread, {
          thinking: false,
          streaming: "",
          streamingAuthor: null,
          status: null,
        });
        await get().load(thread);
      }
    },

    delta(thread, author, piece) {
      const current = threadOf(get(), thread);
      // A bot's wake writes a reply nobody asked for here, so its first piece starts the writing. A channel's
      // pieces count only while its request is writing.
      if (!current.thinking && !botAndThread(thread)) return;
      const streaming =
        current.thinking && current.streamingAuthor === author
          ? current.streaming + piece
          : piece;
      patch(thread, { thinking: true, streaming, streamingAuthor: author });
    },

    status(thread, status) {
      patch(thread, { status });
    },

    added(thread, message) {
      const current = threadOf(get(), thread);
      const messages = current.messages ?? [];
      if (messages.some((existing) => existing.id === message.id)) return;
      // A saved reply replaces the text that was streaming for its bot.
      const finishes =
        message.author !== "user" &&
        current.streamingAuthor === (message.speaker ?? null);
      patch(thread, {
        messages: [...messages, message],
        ...(finishes ? { streaming: "", streamingAuthor: null } : {}),
      });
    },

    forget(thread) {
      set((state) => {
        const threads = { ...state.threads };
        delete threads[thread];
        return { threads };
      });
    },

    forgetBot(bot) {
      const prefix = `bot:${bot}:`;
      set((state) => ({
        threads: Object.fromEntries(
          Object.entries(state.threads).filter(
            ([key]) => !key.startsWith(prefix),
          ),
        ),
      }));
    },
  };
});
