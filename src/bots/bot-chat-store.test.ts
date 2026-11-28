import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ChatMessage, TurnRecord } from "@/bindings";

const mocks = vi.hoisted(() => ({
  botsConversation: vi.fn(),
  botsTurns: vi.fn(),
  botsQueueSend: vi.fn(),
  botsStopAndSend: vi.fn(),
  botsStopTurn: vi.fn(),
  botsStop: vi.fn(),
  botsQueueCancel: vi.fn(),
  botsRetry: vi.fn(),
  botsQueueRun: vi.fn(),
  botsDenyAccess: vi.fn(),
  botsApproveAccess: vi.fn(),
  channelsStop: vi.fn(),
  channelsChat: vi.fn(),
  channelsConversation: vi.fn(),
}));

vi.mock("@/bindings", () => ({ commands: mocks }));

import {
  botAnswering,
  botThread,
  isWriting,
  queuedOf,
  runningTurnOf,
  turnStateOf,
  useBotChatStore,
} from "@/bots/bot-chat-store";

const THREAD = botThread("ada", "t1");
const ok = <T>(data: T) => ({ status: "ok" as const, data });

/** A message the backend saved, with its real id. */
function saved(
  id: string,
  text: string,
  author: ChatMessage["author"],
): ChatMessage {
  return { id, author, text, at: 1, speaker: null };
}

/** A message the chat showed before the backend saved it. */
function local(
  id: string,
  text: string,
  author: ChatMessage["author"],
): ChatMessage {
  return saved(`local-${id}`, text, author);
}

/** A turn of the thread that is not finished. */
function turn(
  id: string,
  state: TurnRecord["state"],
  text = `pergunta ${id}`,
): TurnRecord {
  return { question: saved(id, text, "user"), state };
}

function showing(
  messages: ChatMessage[],
  extra: Partial<ReturnType<typeof threadState>> = {},
) {
  useBotChatStore.setState({
    threads: { [THREAD]: { ...threadState(), messages, ...extra } },
  });
}

function threadState() {
  return {
    messages: null as ChatMessage[] | null,
    turns: [] as TurnRecord[],
    thinking: false,
    streaming: "",
    streamingAuthor: null as string | null,
    status: null,
    requests: 0,
  };
}

function texts(): string[] {
  return (useBotChatStore.getState().threads[THREAD]?.messages ?? []).map(
    (message) => message.text,
  );
}

function current() {
  return useBotChatStore.getState().threads[THREAD];
}

function resetMocks() {
  for (const mock of Object.values(mocks)) mock.mockReset();
  mocks.botsConversation.mockResolvedValue(ok([]));
  mocks.botsTurns.mockResolvedValue(ok([]));
  mocks.botsStop.mockResolvedValue(ok(true));
  mocks.botsStopTurn.mockResolvedValue(ok(true));
  mocks.channelsStop.mockResolvedValue(ok(true));
}

describe("loading a conversation that is already on screen", () => {
  beforeEach(() => {
    useBotChatStore.setState({ threads: {} });
    resetMocks();
  });

  it("shows each message once: the saved copy replaces the one shown before", async () => {
    mocks.botsConversation.mockResolvedValue(
      ok([saved("u1", "Olá", "user"), saved("b1", "Oi!", "bot")]),
    );
    showing([local("1", "Olá", "user"), local("2", "Oi!", "bot")]);

    await useBotChatStore.getState().load(THREAD);

    expect(texts()).toEqual(["Olá", "Oi!"]);
  });

  it("keeps a message that arrived from an event while the list was loading", async () => {
    mocks.botsConversation.mockResolvedValue(ok([saved("u1", "Olá", "user")]));
    showing([saved("ev-1", "Pedido de acesso", "bot")]);

    await useBotChatStore.getState().load(THREAD);

    expect(texts()).toEqual(["Olá", "Pedido de acesso"]);
  });

  it("reads the turns with the conversation, so a queue is restored after a reopen", async () => {
    mocks.botsConversation.mockResolvedValue(ok([saved("u1", "Olá", "user")]));
    mocks.botsTurns.mockResolvedValue(ok([turn("q1", "queued", "E depois?")]));

    await useBotChatStore.getState().load(THREAD);

    expect(queuedOf(current())).toEqual([turn("q1", "queued", "E depois?")]);
    expect(texts()).toEqual(["Olá"]);
  });
});

describe("sending to a bot", () => {
  beforeEach(() => {
    useBotChatStore.setState({ threads: {} });
    resetMocks();
  });

  it("shows the conversation as the backend saved it, with a request below the reply it follows", async () => {
    mocks.botsQueueSend.mockResolvedValue(
      ok({ status: "answered", reply: { ok: true, text: "Olá" } }),
    );
    mocks.botsConversation.mockResolvedValue(
      ok([
        saved("u1", "oi", "user"),
        saved("b1", "Olá", "bot"),
        saved("r1", "Preciso ler o projeto.", "bot"),
      ]),
    );

    await useBotChatStore.getState().send(THREAD, "oi");

    expect(texts()).toEqual(["oi", "Olá", "Preciso ler o projeto."]);
  });

  it("names the message by its turn, so the saved copy replaces the one shown before", async () => {
    let savedId = "";
    mocks.botsQueueSend.mockImplementation(
      (_bot: string, _thread: string, turnId: string) => {
        savedId = turnId;
        return Promise.resolve(
          ok({ status: "answered", reply: { ok: true, text: "Olá" } }),
        );
      },
    );
    mocks.botsConversation.mockImplementation(() =>
      Promise.resolve(
        ok([saved(savedId, "oi", "user"), saved("b1", "Olá", "bot")]),
      ),
    );

    await useBotChatStore.getState().send(THREAD, "oi");

    expect(savedId).toMatch(/^[0-9a-f-]{36}$/);
    expect(texts()).toEqual(["oi", "Olá"]);
  });

  it("queues a message sent while the bot answers: it waits in the queue, outside the conversation", async () => {
    showing([saved("u1", "primeira", "user")], {
      turns: [turn("u1", "running", "primeira")],
      thinking: true,
      requests: 1,
    });
    let queuedId = "";
    mocks.botsQueueSend.mockImplementation(
      (_bot: string, _thread: string, turnId: string) => {
        queuedId = turnId;
        return Promise.resolve(ok({ status: "queued" }));
      },
    );
    mocks.botsTurns.mockImplementation(() =>
      Promise.resolve(
        ok([
          turn("u1", "running", "primeira"),
          turn(queuedId, "queued", "segunda"),
        ]),
      ),
    );
    mocks.botsConversation.mockResolvedValue(
      ok([saved("u1", "primeira", "user")]),
    );

    await useBotChatStore.getState().send(THREAD, "segunda");

    expect(mocks.botsQueueSend).toHaveBeenCalledWith(
      "ada",
      "t1",
      queuedId,
      "segunda",
    );
    expect(texts()).toEqual(["primeira"]);
    expect(queuedOf(current()).map((item) => item.question.text)).toEqual([
      "segunda",
    ]);
  });

  it("leaves a request error as a line in the conversation, after the thread is read again", async () => {
    mocks.botsQueueSend.mockResolvedValue({
      status: "error",
      error: { kind: "invalidBot", message: "nada" },
    });
    mocks.botsConversation.mockResolvedValue(ok([]));

    await useBotChatStore.getState().send(THREAD, "oi");

    const messages = current().messages ?? [];
    expect(messages.map((message) => message.author)).toEqual(["error"]);
    expect(current().thinking).toBe(false);
  });
});

describe("Parar e enviar and stopping by turn", () => {
  beforeEach(() => {
    useBotChatStore.setState({ threads: {} });
    resetMocks();
  });

  it("stops the turn being answered by its id, not the thread", async () => {
    showing([], { turns: [turn("t-run", "running")], thinking: true });

    await useBotChatStore.getState().stop(THREAD);

    expect(mocks.botsStopTurn).toHaveBeenCalledWith("ada", "t1", "t-run");
    expect(mocks.botsStop).not.toHaveBeenCalled();
  });

  it("falls back to the thread when no turn of the bot is listed as running, such as a wake's reply", async () => {
    showing([], { thinking: true });

    await useBotChatStore.getState().stop(THREAD);

    expect(mocks.botsStop).toHaveBeenCalledWith("ada", "t1");
  });

  it("sends Parar e enviar naming the running turn, so only that one is stopped", async () => {
    showing([], {
      turns: [turn("t-run", "running")],
      thinking: true,
      requests: 1,
    });
    mocks.botsStopAndSend.mockResolvedValue(ok({ status: "queued" }));

    await useBotChatStore.getState().stopAndSend(THREAD, "agora isto");

    expect(mocks.botsStopAndSend).toHaveBeenCalledWith(
      "ada",
      "t1",
      "t-run",
      expect.stringMatching(/^[0-9a-f-]{36}$/),
      "agora isto",
    );
  });

  it("passes no turn when nothing is running, so the message is only queued or sent", async () => {
    mocks.botsStopAndSend.mockResolvedValue(
      ok({ status: "answered", reply: { ok: true, text: "ok" } }),
    );

    await useBotChatStore.getState().stopAndSend(THREAD, "oi");

    expect(mocks.botsStopAndSend).toHaveBeenCalledWith(
      "ada",
      "t1",
      null,
      expect.any(String),
      "oi",
    );
  });
});

describe("cancelling a queued message and running the queue", () => {
  beforeEach(() => {
    useBotChatStore.setState({ threads: {} });
    resetMocks();
  });

  it("cancels a queued message and reads the turns again", async () => {
    mocks.botsQueueCancel.mockResolvedValue(ok(null));
    mocks.botsTurns.mockResolvedValue(ok([]));

    await useBotChatStore.getState().cancelQueued(THREAD, "q1");

    expect(mocks.botsQueueCancel).toHaveBeenCalledWith("ada", "t1", "q1");
    expect(mocks.botsTurns).toHaveBeenCalledWith("ada", "t1");
    expect(queuedOf(current() ?? { ...threadState(), turns: [] })).toEqual([]);
  });

  it("refuses a cancel that came too late: the error reaches the caller", async () => {
    mocks.botsQueueCancel.mockResolvedValue({
      status: "error",
      error: { kind: "turnNotQueued", message: "já começou" },
    });

    await expect(
      useBotChatStore.getState().cancelQueued(THREAD, "q1"),
    ).rejects.toThrow("já começou");
  });

  it("sends the queued messages of a free thread, streaming them", async () => {
    showing([], { turns: [turn("q1", "queued", "depois")] });
    mocks.botsQueueRun.mockResolvedValue(ok(null));

    await useBotChatStore.getState().runQueue(THREAD);

    expect(mocks.botsQueueRun).toHaveBeenCalledWith("ada", "t1");
    expect(current().thinking).toBe(false);
  });

  it("retries an interrupted turn on purpose, and only that call asks the engine", async () => {
    mocks.botsRetry.mockResolvedValue(
      ok({ status: "answered", reply: { ok: true, text: "de novo" } }),
    );

    await useBotChatStore.getState().retry(THREAD, "i1");

    expect(mocks.botsRetry).toHaveBeenCalledTimes(1);
    expect(mocks.botsRetry).toHaveBeenCalledWith("ada", "t1", "i1");
  });
});

describe("the screen follows the turns of a bot", () => {
  beforeEach(() => {
    useBotChatStore.setState({ threads: {} });
    resetMocks();
  });

  it("reads the turns and the conversation again, and stops writing when nothing runs", async () => {
    showing([], { thinking: true, turns: [turn("t-run", "running")] });
    mocks.botsTurns.mockResolvedValue(ok([]));
    mocks.botsConversation.mockResolvedValue(
      ok([saved("t-run", "oi", "user")]),
    );

    await useBotChatStore.getState().turnsChanged(THREAD);

    expect(current().turns).toEqual([]);
    expect(current().thinking).toBe(false);
    expect(texts()).toEqual(["oi"]);
  });

  it("keeps writing while a turn still runs", async () => {
    showing([], { thinking: true });
    mocks.botsTurns.mockResolvedValue(ok([turn("t-run", "running")]));

    await useBotChatStore.getState().turnsChanged(THREAD);

    expect(current().thinking).toBe(true);
    expect(runningTurnOf(current())).toBe("t-run");
  });

  it("a reply saved since the last change ends the text that streamed for it", async () => {
    showing([saved("u1", "oi", "user")], {
      thinking: true,
      streaming: "Olá, como vai",
      streamingAuthor: "ada",
    });
    mocks.botsConversation.mockResolvedValue(
      ok([saved("u1", "oi", "user"), saved("b1", "Olá, como vai", "bot")]),
    );
    mocks.botsTurns.mockResolvedValue(ok([turn("t2", "running", "segunda")]));

    await useBotChatStore.getState().turnsChanged(THREAD);

    expect(current().streaming).toBe("");
    expect(current().streamingAuthor).toBeNull();
    expect(current().thinking).toBe(true);
  });

  it("keeps the text being written when no reply was saved since", async () => {
    showing([saved("u1", "oi", "user")], {
      thinking: true,
      streaming: "Olá",
      streamingAuthor: "ada",
    });
    mocks.botsConversation.mockResolvedValue(ok([saved("u1", "oi", "user")]));
    mocks.botsTurns.mockResolvedValue(ok([turn("t2", "running", "segunda")]));

    await useBotChatStore.getState().turnsChanged(THREAD);

    expect(current().streaming).toBe("Olá");
    expect(current().thinking).toBe(true);
  });

  it("a wake that streams starts the writing of a bot's thread", () => {
    showing([]);

    useBotChatStore.getState().delta(THREAD, "ada", "Olá");
    useBotChatStore.getState().delta(THREAD, "ada", ", tudo bem");

    expect(current().thinking).toBe(true);
    expect(current().streaming).toBe("Olá, tudo bem");
    expect(current().streamingAuthor).toBe("ada");
  });

  it("does not start the writing of a channel from a stray piece", () => {
    showing([]);

    useBotChatStore.getState().delta("channel:dev", "ada", "Olá");

    expect(useBotChatStore.getState().threads["channel:dev"]).toBeUndefined();
  });

  it("names a turn's state for its message, and writing counts running turns and requests", () => {
    const thread = {
      ...threadState(),
      turns: [turn("i1", "interrupted"), turn("r1", "running")],
    };

    expect(turnStateOf(thread, "i1")).toBe("interrupted");
    expect(turnStateOf(thread, "other")).toBeNull();
    expect(isWriting(thread)).toBe(true);
    expect(isWriting({ ...threadState(), turns: [turn("q", "queued")] })).toBe(
      false,
    );
    useBotChatStore.setState({ threads: { [THREAD]: thread } });
    expect(botAnswering(useBotChatStore.getState(), "ada")).toBe(true);
  });
});

describe("a bot answers in one thread at a time", () => {
  it("knows a bot is answering when any of its threads is, and no other bot", () => {
    const answering = { ...threadState(), thinking: true };
    useBotChatStore.setState({
      threads: { [botThread("ada", "t2")]: answering },
    });

    const state = useBotChatStore.getState();
    expect(botAnswering(state, "ada")).toBe(true);
    expect(botAnswering(state, "bento")).toBe(false);
  });

  it("forgets every thread of a deleted bot and keeps the others", () => {
    const empty = threadState();
    useBotChatStore.setState({
      threads: {
        [botThread("ada", "t1")]: empty,
        [botThread("ada", "t2")]: empty,
        [botThread("bento", "t1")]: empty,
      },
    });

    useBotChatStore.getState().forgetBot("ada");

    expect(Object.keys(useBotChatStore.getState().threads)).toEqual([
      botThread("bento", "t1"),
    ]);
  });
});

describe("stopping an answer", () => {
  beforeEach(() => {
    useBotChatStore.setState({ threads: {} });
    resetMocks();
  });

  it("stops a channel by the channel", async () => {
    await useBotChatStore.getState().stop("channel:dev");

    expect(mocks.channelsStop).toHaveBeenCalledWith("dev");
    expect(mocks.botsStop).not.toHaveBeenCalled();
  });
});
