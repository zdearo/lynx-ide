import { create } from "zustand";

import {
  commands,
  type ChatMessage,
  type ConversationPage,
  type ImageUpload,
  type TurnRecord,
} from "@/bindings";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { dropStream, dropStreams } from "@/bots/use-streamed-text";
import { isPending } from "@/bots/access-request-model";
import { saveReadingPosition } from "@/bots/conversation-history";
import { markPerformanceActivity } from "@/settings/performance-probe";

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
  olderCursor?: string | null;
  pendingRequests?: ChatMessage[];
  /** The bot's turns that are not finished: queued, running, or interrupted, oldest first. */
  turns: TurnRecord[];
  /** Someone is writing here: a request from this screen, a turn that runs, or a wake's reply. */
  thinking: boolean;
  /** The reply's text so far, and the bot writing it. In a channel one bot writes at a time. */
  streaming: string;
  streamingAuthor: string | null;
  /** Counts the streams written here: a new reply opens a new one, so the screen can tell them apart. */
  streamId: number;
  /** Saved replies whose text is still being drawn, mapped to the stream they were written in. */
  draining: Record<string, number>;
  /**
   * The request in flight has saved its reply. A piece that still comes for it, with no turn running, would
   * open a second bubble with the same text, so it is dropped. A new request clears this.
   */
  ended: boolean;
  /** A channel's answer status. Null in a bot's own chat, and before the first status arrives. */
  status: AnswerStatus | null;
  /** Requests from this screen whose answer is not finished yet. */
  requests: number;
  /** Access requests whose decision is on its way, by message. A second decision waits for the first. */
  deciding: Record<string, true>;
}

interface ChatState {
  threads: Record<string, Thread>;
  /** Throws when the conversation cannot be read; the screen says so. */
  load: (thread: string) => Promise<void>;
  /** Reuses a recent successful history snapshot, not a partial stream. */
  ensureHistory: (thread: string) => Promise<void>;
  loadOlder: (thread: string) => Promise<ChatMessage[]>;
  readAround: (thread: string, message: string) => Promise<ConversationPage>;
  /**
   * Sends a message. In a thread that is answering, the message waits in its queue and returns at once.
   * Resolves true when the message was accepted, false when it failed (the error is shown in the thread).
   */
  send: (thread: string, text: string, image?: ImageUpload) => Promise<boolean>;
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
  /**
   * Approves or denies a bot's request. Approving wakes the bot to go on. A request is decided once: a call
   * for one that is being decided, or already answered, does nothing.
   */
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
  /** A saved reply has finished drawing its text. */
  settled: (thread: string, message: string) => void;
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
  streamId: 0,
  draining: {},
  ended: false,
  status: null,
  requests: 0,
  deciding: {},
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

/** The key of one stream's pacing: the live reply and the saved message that ends it share it. */
export const streamKeyOf = (thread: string, streamId: number) =>
  `${thread}#${streamId}`;

/**
 * Whether a saved message is the reply that ends the stream of `author`. A channel's reply matches its speaker.
 * A bot's own chat has one bot, and its reply has no speaker; a request card is never the reply.
 */
function endsStreamOf(
  thread: string,
  message: ChatMessage,
  author: string | null,
): boolean {
  if (message.request || (message.image && !message.text)) return false;
  if (isChannel(thread))
    return message.author !== "user" && message.speaker === author;
  return message.author === "bot";
}

/** The newest reply saved since `before` that ends the stream of its author. */
function savedReplyOf(
  thread: string,
  before: Set<string>,
  saved: ChatMessage[],
  author: string | null,
): ChatMessage | null {
  const fresh = saved.filter(
    (message) =>
      !before.has(message.id) && endsStreamOf(thread, message, author),
  );
  return fresh[fresh.length - 1] ?? null;
}

/**
 * Forgets a stream's kept position once nothing draws it. A saved reply still drawing its text keeps it, so
 * the visible prefix is not typed again from the start when the message mounts.
 */
function releaseStream(
  thread: string,
  streamId: number,
  draining: Record<string, number>,
) {
  if (Object.values(draining).includes(streamId)) return;
  dropStream(streamKeyOf(thread, streamId));
}

/**
 * The stream ends with its saved reply. A finished reply keeps drawing its text in its place; a stopped or
 * empty one shows at once, since the person asked it to stop.
 */
function endedBy(
  thread: string,
  saved: ChatMessage,
  streamId: number,
  draining: Record<string, number>,
): Partial<Thread> {
  const drains = saved.author === "bot" && !saved.stopped && saved.text !== "";
  // A stopped or empty reply is not drawn, so its stream's kept position goes now.
  if (!drains) dropStream(streamKeyOf(thread, streamId));
  return {
    streaming: "",
    streamingAuthor: null,
    draining: drains ? { ...draining, [saved.id]: streamId } : draining,
    ended: true,
  };
}

/** Whether a bot is answering in any of its threads. It answers in one at a time. */
export function botAnswering(state: ChatState, bot: string): boolean {
  const prefix = `bot:${bot}:`;
  return Object.entries(state.threads).some(
    ([key, thread]) => key.startsWith(prefix) && isWriting(thread),
  );
}

// Messages shown before the backend has saved them get a local id, until the next load.
let localId = 0;

const PAGE_LIMIT = 30;

const nowSeconds = () => Math.floor(Date.now() / 1000);

interface ThreadReads {
  next: number;
  history: number;
  lastHistoryRead?: number;
  opening?: Promise<void>;
  paged?: boolean;
  more?: Promise<ChatMessage[]>;
  turns: number;
  /** The question is only optimistic until the submission returns from the backend. */
  pending: Set<string>;
}

export const useBotChatStore = create<ChatState>((set, get) => {
  const readsByThread = new Map<string, ThreadReads>();
  const readsOf = (thread: string) => {
    let reads = readsByThread.get(thread);
    if (!reads) {
      reads = { next: 0, history: 0, turns: 0, pending: new Set() };
      readsByThread.set(thread, reads);
    }
    return reads;
  };
  // The record is also a lifetime token: forgetting a thread invalidates outstanding reads,
  // even if the same key is later loaded again.
  const stillHere = (thread: string, reads: ThreadReads) =>
    readsByThread.get(thread) === reads;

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

  /** Keeps a local queue entry while its request is in flight, unless it has already been saved. */
  const withPendingTurns = (
    turns: TurnRecord[],
    current: Thread,
    reads: ThreadReads,
    messages = current.messages ?? [],
  ) => {
    if (reads.pending.size === 0) return turns;
    const known = new Set([
      ...turns.map(({ question }) => question.id),
      ...messages.map(({ id }) => id),
    ]);
    const pending = current.turns.filter(
      ({ question, state }) =>
        state === "queued" &&
        reads.pending.has(question.id) &&
        !known.has(question.id),
    );
    return pending.length === 0 ? turns : [...turns, ...pending];
  };

  /** A cancellation rereads only the turns; it must not supersede a useful history read. */
  const reloadTurns = async (thread: string) => {
    const key = botAndThread(thread);
    if (!key) return;
    const reads = readsOf(thread);
    const version = ++reads.next;
    const turns = await unwrap(commands.botsTurns(key.bot, key.thread));
    if (!stillHere(thread, reads) || version <= reads.turns) return;
    reads.turns = version;
    patch(thread, {
      turns: withPendingTurns(turns, threadOf(get(), thread), reads),
    });
  };

  /** Reads history and, for a bot, its unfinished turns. Returns whether it applied those turns. */
  const readConversation = async (thread: string) => {
    const key = botAndThread(thread);
    const reads = readsOf(thread);
    const version = ++reads.next;
    const paged = reads.paged;
    const hasPreviousPage = reads.lastHistoryRead !== undefined;
    const beforeRead = threadOf(get(), thread).messages;
    const [page, readTurns] = await Promise.all([
      paged
        ? unwrap(
            commands.botsConversationPage(thread, null, null, null, PAGE_LIMIT),
          )
        : unwrap(
            isChannel(thread)
              ? commands.channelsConversation(idOf(thread))
              : commands.botsConversation(key?.bot ?? "", key?.thread ?? ""),
          ).then((messages) => ({
            messages,
            olderCursor: null,
            newerCursor: null,
            pendingRequests: [],
          })),

      key
        ? unwrap(commands.botsTurns(key.bot, key.thread))
        : Promise.resolve<TurnRecord[]>([]),
    ]);
    // Reads may return out of order, especially when changing views during an answer. A newer
    // successful history read already included its turns (or an even newer turns-only read did).
    if (!stillHere(thread, reads) || version <= reads.history) return false;
    reads.history = version;
    reads.lastHistoryRead = Date.now();
    const takesTurns = key !== null && version > reads.turns;
    if (takesTurns) reads.turns = version;

    const state = threadOf(get(), thread);
    const { messages: loaded } = page;
    const shown = state.messages ?? [];
    const loadedIds = new Set(loaded.map(({ id }) => id));
    // Keep events that arrived during the read. An optimistic question remains only while its
    // submission is pending and until its saved copy replaces it.
    const overlap = paged
      ? shown.findIndex((message) => loadedIds.has(message.id))
      : -1;
    const notReplaced = ({ id }: ChatMessage) => {
      if (!id.startsWith("local-")) return !loadedIds.has(id);
      const turn = id.slice("local-".length);
      return reads.pending.has(turn) && !loadedIds.has(turn);
    };
    const pendingById = new Map(
      page.pendingRequests.map((message) => [message.id, message]),
    );
    // Keep a contiguous prefix the person already paged in. A refreshed window
    // supersedes it if there is no overlap after a long period away.
    const prefix =
      overlap > 0
        ? shown
            .slice(0, overlap)
            .filter(
              (message) =>
                notReplaced(message) &&
                !(
                  message.request &&
                  isPending(message.request) &&
                  !pendingById.has(message.id)
                ),
            )
            .map((message) => pendingById.get(message.id) ?? message)
        : [];
    const presentBefore = new Set(beforeRead?.map(({ id }) => id));
    const candidates =
      paged && hasPreviousPage && overlap === -1
        ? shown.filter(
            ({ id }) => id.startsWith("local-") || !presentBefore.has(id),
          )
        : shown.slice(Math.max(0, overlap));
    const extra = candidates.filter(notReplaced);
    const messages = [...prefix, ...loaded, ...extra];
    const turns = takesTurns
      ? withPendingTurns(readTurns, state, reads, messages)
      : state.turns;
    const ids = new Set(messages.map((message) => message.id));
    const draining = Object.fromEntries(
      Object.entries(state.draining).filter(([id]) => ids.has(id)),
    );
    // A bot's saved reply ends its stream. A stopped one saved after a newer turn started does not: that
    // turn's text is the stream now. A reply that arrives while a turn is active is drawn even when no
    // piece came first; history loaded when nothing is being written is not.
    const running = turns.some((turn) => turn.state === "running");
    const active =
      state.messages !== null && (isWriting(state) || state.streaming !== "");
    const found =
      // History from before a newer turn snapshot can add saved messages, but it must not end
      // the stream that belongs to the newer state.
      takesTurns && active
        ? savedReplyOf(
            thread,
            new Set(shown.map((message) => message.id)),
            loaded,
            state.streamingAuthor,
          )
        : null;
    const saved = found && !(found.stopped && running) ? found : null;
    // A reply with no piece before it opens its own stream, so its drawing starts from nothing.
    const streamId =
      state.streaming === "" ? state.streamId + 1 : state.streamId;
    patch(thread, {
      messages,
      ...(paged
        ? {
            pendingRequests: page.pendingRequests,
            olderCursor:
              prefix.length > 0 ? state.olderCursor : page.olderCursor,
          }
        : {}),
      turns,
      draining,
      ...(saved
        ? { ...endedBy(thread, saved, streamId, draining), streamId }
        : {}),
    });
    return takesTurns;
  };

  /** Once no request from this screen is left and no turn runs, the thread stops writing. */
  const settleWriting = (thread: string, streamAtRead: number) => {
    const current = threadOf(get(), thread);
    // Do not settle an unrelated wake whose stream started while the read was in flight.
    if (
      current.requests === 0 &&
      runningTurnOf(current) === null &&
      (current.streamId === streamAtRead || current.streaming === "")
    ) {
      releaseStream(thread, current.streamId, current.draining);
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
    const reads = readsOf(thread);
    const before = threadOf(get(), thread);
    const writingBefore = isWriting(before);
    if (!writingBefore) releaseStream(thread, before.streamId, before.draining);
    patch(thread, {
      requests: before.requests + 1,
      thinking: true,
      ended: false,
      ...(writingBefore
        ? {}
        : { streaming: "", streamingAuthor: null, status: null }),
    });
    try {
      await call();
    } finally {
      if (stillHere(thread, reads)) {
        const current = threadOf(get(), thread);
        patch(thread, { requests: current.requests - 1 });
        // The screen keeps what it shows when the reread fails; the next turn change reads again.
        await readConversation(thread).catch(() => undefined);
        if (stillHere(thread, reads)) settleWriting(thread, current.streamId);
      }
    }
  };

  /** Shows a message the person sent, then runs its request. A failed request leaves an error line. */
  const submit = async (
    thread: string,
    turn: string,
    text: string,
    call: () => Promise<unknown>,
  ): Promise<boolean> => {
    const reads = readsOf(thread);
    reads.pending.add(turn);
    // Shown as a message when the thread is free, and as a queued turn while it answers.
    if (isWriting(threadOf(get(), thread))) queue(thread, turn, text);
    else add(thread, "user", text, `local-${turn}`);
    try {
      await answer(thread, async () => {
        try {
          return await call();
        } finally {
          reads.pending.delete(turn);
        }
      });
      return true;
    } catch (error) {
      if (stillHere(thread, reads)) add(thread, "error", errorMessage(error));
      return false;
    }
  };

  return {
    threads: {},

    async load(thread) {
      await readConversation(thread);
    },

    ensureHistory(thread) {
      const reads = readsOf(thread);
      if (reads.opening) return reads.opening;
      const alreadyPaged = reads.paged;
      reads.paged = true;
      if (
        alreadyPaged &&
        reads.lastHistoryRead !== undefined &&
        Date.now() - reads.lastHistoryRead < 60_000 &&
        threadOf(get(), thread).messages !== null
      )
        return Promise.resolve();
      reads.opening = readConversation(thread)
        .then(() => undefined)
        .finally(() => {
          reads.opening = undefined;
        });
      return reads.opening;
    },

    loadOlder(thread) {
      const reads = readsOf(thread);
      if (reads.more) return reads.more;
      const cursor = threadOf(get(), thread).olderCursor;
      if (!cursor) return Promise.resolve([]);
      reads.more = unwrap(
        commands.botsConversationPage(thread, cursor, null, null, PAGE_LIMIT),
      )
        .then((page) => {
          const current = threadOf(get(), thread);
          if (!stillHere(thread, reads) || cursor !== current.olderCursor)
            return [];
          const known = new Set(current.messages?.map((message) => message.id));
          const older = page.messages.filter(({ id }) => !known.has(id));
          patch(thread, {
            messages: [...older, ...(current.messages ?? [])],
            olderCursor: page.olderCursor,
          });
          return older;
        })
        .finally(() => {
          reads.more = undefined;
        });
      return reads.more;
    },

    readAround(thread, message) {
      return unwrap(
        commands.botsConversationPage(thread, null, message, null, PAGE_LIMIT),
      );
    },

    async send(thread, text, image) {
      const key = botAndThread(thread);
      if (!key) {
        // A channel answers one message at a time, and shows each message as it happens, through events.
        if (image || threadOf(get(), thread).thinking) return false;
        const sent = text.trim();
        const reads = readsOf(thread);
        patch(thread, {
          thinking: true,
          streaming: "",
          streamingAuthor: null,
          status: null,
        });
        let accepted = false;
        try {
          await unwrap(commands.channelsChat(idOf(thread), sent));
          accepted = true;
        } catch (error) {
          if (stillHere(thread, reads))
            add(thread, "error", errorMessage(error));
        } finally {
          if (stillHere(thread, reads)) {
            patch(thread, {
              thinking: false,
              streaming: "",
              streamingAuthor: null,
              status: null,
            });
          }
        }
        return accepted;
      }
      const sent = text.trim();
      if (!sent && !image) return false;
      const turn = newTurnId();
      return submit(thread, turn, sent, () =>
        unwrap(
          image
            ? commands.botsSendImage(key.bot, key.thread, turn, sent, image)
            : commands.botsQueueSend(key.bot, key.thread, turn, sent),
        ),
      );
    },

    async stopAndSend(thread, text) {
      const key = botAndThread(thread);
      const sent = text.trim();
      if (!key || !sent) return;
      const turn = newTurnId();
      // The turn being answered is named, so the backend stops only that one.
      const stopTurn = runningTurnOf(threadOf(get(), thread));
      // The stopped text is shown as it was saved; the next reply must not continue it.
      const current = threadOf(get(), thread);
      releaseStream(thread, current.streamId, current.draining);
      patch(thread, { streaming: "", streamingAuthor: null });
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
      const reads = readsOf(thread);
      try {
        await unwrap(commands.botsQueueCancel(key.bot, key.thread, turn));
        // The acknowledgement supersedes snapshots taken before the cancellation.
        reads.pending.delete(turn);
        if (stillHere(thread, reads)) {
          reads.turns = ++reads.next;
          patch(thread, {
            turns: threadOf(get(), thread).turns.filter(
              ({ question }) => question.id !== turn,
            ),
          });
        }
      } finally {
        if (stillHere(thread, reads)) {
          await reloadTurns(thread).catch(() => undefined);
        }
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
      const reads = readsOf(thread);
      const streamAtRead = threadOf(get(), thread).streamId;
      // The reload ends the stream when its reply was saved, so the reply drains in place.
      const tookTurns = await readConversation(thread);
      if (tookTurns && stillHere(thread, reads)) {
        settleWriting(thread, streamAtRead);
      }
    },

    async decideAccess(thread, bot, messageId, approve) {
      const current = threadOf(get(), thread);
      const request = (
        current.messages?.find((message) => message.id === messageId) ??
        current.pendingRequests?.find((message) => message.id === messageId)
      )?.request;
      if (
        !request ||
        current.deciding[messageId] ||
        !isPending(request) ||
        (request.afterReply &&
          typeof current.draining[request.afterReply] === "number")
      )
        return;
      const id = botAndThread(thread)?.thread ?? "";
      // An idle approval starts an answer. An approval during another turn queues
      // its continuation on the backend and must not reset that turn's stream.
      const writesNow =
        approve &&
        request.kind !== "configuration" &&
        request.kind !== "githubReview" &&
        !isWriting(current);
      const reads = readsOf(thread);
      patch(thread, { deciding: { ...current.deciding, [messageId]: true } });
      const apply = () =>
        approve
          ? unwrap(commands.botsApproveAccess(bot, id, messageId))
          : unwrap(commands.botsDenyAccess(bot, id, messageId));
      try {
        if (writesNow) await answer(thread, apply);
        else {
          try {
            await apply();
          } finally {
            if (stillHere(thread, reads)) await readConversation(thread);
          }
        }
      } finally {
        if (stillHere(thread, reads)) {
          const deciding = { ...threadOf(get(), thread).deciding };
          delete deciding[messageId];
          patch(thread, { deciding });
        }
      }
    },

    delta(thread, author, piece) {
      const current = threadOf(get(), thread);
      // A bot's wake writes a reply nobody asked for here, so its first piece starts the writing. A channel's
      // pieces count only while its request is writing.
      if (!current.thinking && !botAndThread(thread)) return;
      // The reply of the request in flight is saved, and no turn runs: this piece is its late tail.
      if (
        current.ended &&
        current.thinking &&
        runningTurnOf(current) === null
      ) {
        return;
      }
      // A piece goes on the text only from the same author, and only while that text has not ended.
      const continues =
        current.thinking &&
        current.streaming !== "" &&
        current.streamingAuthor === author;
      markPerformanceActivity("botStream");
      patch(thread, {
        thinking: true,
        streaming: continues ? current.streaming + piece : piece,
        streamingAuthor: author,
        streamId: continues ? current.streamId : current.streamId + 1,
        // The guard above let this piece through, so it belongs to a series that is accepted now.
        ended: false,
      });
    },

    status(thread, status) {
      patch(thread, { status });
    },

    added(thread, message) {
      const current = threadOf(get(), thread);
      const messages = current.messages ?? [];
      if (messages.some((existing) => existing.id === message.id)) return;
      // A saved reply ends the text that was streaming for its bot, and then drains in its place.
      // A reply announced while the person's request is still writing is drawn, with or without pieces before it.
      // Before any piece, a channel names the writer in its status.
      const writer = current.streamingAuthor ?? current.status?.author ?? null;
      const finishes =
        (current.streaming !== "" || current.thinking) &&
        endsStreamOf(thread, message, writer);
      const streamId =
        current.streaming === "" ? current.streamId + 1 : current.streamId;
      patch(thread, {
        messages: [...messages, message],
        ...(finishes
          ? {
              ...endedBy(thread, message, streamId, current.draining),
              streamId,
            }
          : {}),
      });
    },

    settled(thread, message) {
      const current = threadOf(get(), thread);
      if (!(message in current.draining)) return;
      patch(thread, {
        draining: Object.fromEntries(
          Object.entries(current.draining).filter(([id]) => id !== message),
        ),
      });
    },

    forget(thread) {
      saveReadingPosition(thread, null);
      readsByThread.delete(thread);
      dropStreams(`${thread}#`);
      set((state) => {
        const threads = { ...state.threads };
        delete threads[thread];
        return { threads };
      });
    },

    forgetBot(bot) {
      const prefix = `bot:${bot}:`;
      for (const key of readsByThread.keys()) {
        if (!key.startsWith(prefix)) continue;
        saveReadingPosition(key, null);
        readsByThread.delete(key);
      }
      dropStreams(prefix);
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
