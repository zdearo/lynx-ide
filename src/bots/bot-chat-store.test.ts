import { beforeEach, describe, expect, it, vi } from "vitest";

import type { AccessRequest, ChatMessage, TurnRecord } from "@/bindings";

const mocks = vi.hoisted(() => ({
  botsConversation: vi.fn(),
  botsConversationPage: vi.fn(),
  botsTurns: vi.fn(),
  botsQueueSend: vi.fn(),
  botsSendImage: vi.fn(),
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

const streams = vi.hoisted(() => ({
  dropStream: vi.fn(),
  dropStreams: vi.fn(),
}));
vi.mock("@/bots/use-streamed-text", () => streams);

import {
  botAnswering,
  botThread,
  channelThread,
  isWriting,
  queuedOf,
  runningTurnOf,
  turnStateOf,
  useBotChatStore,
} from "@/bots/bot-chat-store";

const THREAD = botThread("ada", "t1");
const ok = <T>(data: T) => ({ status: "ok" as const, data });

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((finish) => {
    resolve = finish;
  });
  return { promise, resolve };
}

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
    streamId: 0,
    draining: {} as Record<string, number>,
    ended: false,
    status: null,
    requests: 0,
    deciding: {} as Record<string, true>,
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

describe("image attachments", () => {
  beforeEach(() => {
    resetMocks();
    useBotChatStore.getState().forget(THREAD);
    showing([]);
  });

  it("sends an image without a caption and never falls back to a text-only command", async () => {
    const image = { name: "chart.png", data: "png-data" };
    mocks.botsSendImage.mockResolvedValue(ok({ status: "queued" }));
    await expect(
      useBotChatStore.getState().send(THREAD, "", image),
    ).resolves.toBe(true);
    expect(mocks.botsSendImage).toHaveBeenCalledWith(
      "ada",
      "t1",
      expect.any(String),
      "",
      image,
    );
    expect(mocks.botsQueueSend).not.toHaveBeenCalled();
    await expect(
      useBotChatStore.getState().send(channelThread("dev"), "", image),
    ).resolves.toBe(false);
    expect(mocks.channelsChat).not.toHaveBeenCalled();
  });

  it("does not mistake a bot-published image for the end of its text reply", () => {
    showing([], {
      thinking: true,
      streaming: "Here is ",
      streamingAuthor: "ada",
    });
    useBotChatStore.getState().added(THREAD, {
      ...saved("image", "", "bot"),
      image: {
        id: "card",
        name: "chart.png",
        width: 16,
        height: 16,
        provider: null,
      },
    });
    expect(current()?.streaming).toBe("Here is ");
    expect(current()?.ended).toBe(false);
    expect(current()?.messages?.[0]?.image?.name).toBe("chart.png");
  });
});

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

describe("conversation reads that overlap", () => {
  beforeEach(() => {
    useBotChatStore.setState({ threads: {} });
    resetMocks();
  });

  it("does not bring back Stop after an older running snapshot follows the completed one", async () => {
    const question = saved("r1", "Primeira", "user");
    const reply = saved("r1-reply", "Tudo certo.", "bot");
    const staleHistory = deferred<ReturnType<typeof ok<ChatMessage[]>>>();
    showing([question], {
      turns: [turn("r1", "running", question.text)],
      thinking: true,
      streaming: "Tudo",
      streamingAuthor: "ada",
      streamId: 3,
    });
    mocks.botsConversation.mockReturnValueOnce(staleHistory.promise);
    mocks.botsTurns.mockResolvedValueOnce(ok([turn("r1", "running")]));
    const reopen = useBotChatStore.getState().load(THREAD);

    mocks.botsConversation.mockResolvedValue(ok([question, reply]));
    await useBotChatStore.getState().turnsChanged(THREAD);
    expect(isWriting(current())).toBe(false);

    staleHistory.resolve(ok([question]));
    await reopen;

    expect(current().turns).toEqual([]);
    expect(isWriting(current())).toBe(false);
    expect(current().draining).toEqual({ "r1-reply": 3 });
    expect(texts()).toEqual(["Primeira", "Tudo certo."]);
  });

  it("does not let an older turns-only refresh restore a finished or cancelled turn", async () => {
    const staleTurns = deferred<ReturnType<typeof ok<TurnRecord[]>>>();
    const readStarted = deferred<void>();
    showing([], { turns: [turn("run", "running"), turn("later", "queued")] });
    mocks.botsQueueCancel.mockResolvedValue(ok(null));
    mocks.botsTurns.mockImplementationOnce(() => {
      readStarted.resolve();
      return staleTurns.promise;
    });
    const cancellation = useBotChatStore
      .getState()
      .cancelQueued(THREAD, "later");
    await readStarted.promise;

    mocks.botsConversation.mockResolvedValue(
      ok([saved("run-reply", "Acabou.", "bot")]),
    );
    await useBotChatStore.getState().turnsChanged(THREAD);
    staleTurns.resolve(ok([turn("run", "running")]));
    await cancellation;

    expect(isWriting(current())).toBe(false);
    expect(texts()).toEqual(["Acabou."]);
  });

  it("merges history without rewinding newer turns or stopping their live reply", async () => {
    const olderHistory = deferred<ReturnType<typeof ok<ChatMessage[]>>>();
    const latestTurn = turn("t2", "running");
    showing([saved("u1", "oi", "user")], {
      thinking: true,
      streaming: "Resposta da segunda",
      streamingAuthor: "ada",
      streamId: 6,
      turns: [latestTurn, turn("later", "queued")],
    });
    mocks.botsConversation.mockReturnValueOnce(olderHistory.promise);
    mocks.botsTurns.mockResolvedValueOnce(ok([turn("u1", "running")]));
    const reopen = useBotChatStore.getState().load(THREAD);

    mocks.botsQueueCancel.mockResolvedValue(ok(null));
    mocks.botsTurns.mockResolvedValue(ok([latestTurn]));
    await useBotChatStore.getState().cancelQueued(THREAD, "later");

    olderHistory.resolve(
      ok([
        saved("u1", "oi", "user"),
        saved("u1-reply", "Primeira resposta", "bot"),
      ]),
    );
    await reopen;

    expect(current().turns).toEqual([latestTurn]);
    expect(current().streaming).toBe("Resposta da segunda");
    expect(current().streamId).toBe(6);
    expect(texts()).toEqual(["oi", "Primeira resposta"]);
  });

  it("versions channels independently, keeping newer history and concurrent chat events", async () => {
    const OLD = channelThread("old");
    const OTHER = channelThread("other");
    const staleHistory = deferred<ReturnType<typeof ok<ChatMessage[]>>>();
    const otherHistory = deferred<ReturnType<typeof ok<ChatMessage[]>>>();
    mocks.channelsConversation
      .mockReturnValueOnce(staleHistory.promise)
      .mockReturnValueOnce(otherHistory.promise)
      .mockResolvedValueOnce(ok([saved("newer", "atualizada", "bot")]));
    const stale = useBotChatStore.getState().load(OLD);
    const other = useBotChatStore.getState().load(OTHER);
    useBotChatStore
      .getState()
      .added(OLD, saved("event", "chegou por evento", "user"));
    await useBotChatStore.getState().load(OLD);
    staleHistory.resolve(ok([saved("older", "versão antiga", "bot")]));
    otherHistory.resolve(ok([saved("other", "outra conversa", "bot")]));
    await Promise.all([stale, other]);

    const { threads } = useBotChatStore.getState();
    expect(threads[OLD]?.messages?.map((m) => m.text)).toEqual([
      "atualizada",
      "chegou por evento",
    ]);
    expect(threads[OTHER]?.messages?.map((m) => m.text)).toEqual([
      "outra conversa",
    ]);
  });

  it("does not resurrect deleted conversations and allows a fresh load", async () => {
    const staleBot = deferred<ReturnType<typeof ok<ChatMessage[]>>>();
    const staleChannel = deferred<ReturnType<typeof ok<ChatMessage[]>>>();
    const channel = channelThread("remove");
    mocks.botsConversation
      .mockReturnValueOnce(staleBot.promise)
      .mockResolvedValue(ok([saved("new", "novo", "user")]));
    mocks.channelsConversation.mockReturnValueOnce(staleChannel.promise);
    const readBot = useBotChatStore.getState().turnsChanged(THREAD);
    const readChannel = useBotChatStore.getState().load(channel);
    useBotChatStore.getState().forgetBot("ada");
    useBotChatStore.getState().forget(channel);
    await useBotChatStore.getState().load(THREAD);

    staleBot.resolve(ok([saved("old", "antigo", "user")]));
    staleChannel.resolve(ok([saved("old", "canal antigo", "user")]));
    await Promise.all([readBot, readChannel]);

    expect(texts()).toEqual(["novo"]);
    expect(useBotChatStore.getState().threads[channel]).toBeUndefined();
  });

  it("does not bring back a forgotten thread when a submission finishes", async () => {
    const submitted = deferred<ReturnType<typeof ok<{ status: "queued" }>>>();
    mocks.botsQueueSend.mockReturnValue(submitted.promise);
    const send = useBotChatStore.getState().send(THREAD, "Mensagem nova");
    useBotChatStore.getState().forget(THREAD);
    submitted.resolve(ok({ status: "queued" }));
    await send;

    expect(useBotChatStore.getState().threads[THREAD]).toBeUndefined();
    expect(mocks.botsConversation).not.toHaveBeenCalled();
  });

  it("does not settle a new wake that started while a turn read was pending", async () => {
    const history = deferred<ReturnType<typeof ok<ChatMessage[]>>>();
    const store = useBotChatStore.getState();
    showing([]);
    mocks.botsConversation.mockReturnValueOnce(history.promise);
    const completed = store.turnsChanged(THREAD);
    store.delta(THREAD, "ada", "Novo aviso");
    history.resolve(ok([]));
    await completed;

    expect(current().thinking).toBe(true);
    expect(current().streaming).toBe("Novo aviso");
  });

  it("does not restore a cancelled turn before the cancellation refresh arrives", async () => {
    const olderHistory = deferred<ReturnType<typeof ok<ChatMessage[]>>>();
    const currentTurns = deferred<ReturnType<typeof ok<TurnRecord[]>>>();
    const refreshStarted = deferred<void>();
    const cancelled = turn("q1", "queued");
    showing([], { turns: [cancelled] });
    mocks.botsConversation.mockReturnValueOnce(olderHistory.promise);
    mocks.botsTurns.mockResolvedValueOnce(ok([cancelled]));
    const reopen = useBotChatStore.getState().load(THREAD);

    mocks.botsQueueCancel.mockResolvedValue(ok(null));
    mocks.botsTurns.mockImplementationOnce(() => {
      refreshStarted.resolve();
      return currentTurns.promise;
    });
    const cancel = useBotChatStore.getState().cancelQueued(THREAD, "q1");
    await refreshStarted.promise;
    olderHistory.resolve(ok([]));
    await reopen;
    expect(queuedOf(current())).toEqual([]);

    currentTurns.resolve(ok([]));
    await cancel;
  });

  it("does not show a locally queued turn again after cancellation is acknowledged", async () => {
    const submitted = deferred<ReturnType<typeof ok<{ status: "queued" }>>>();
    const currentTurn = turn("run", "running");
    showing([], { turns: [currentTurn], thinking: true });
    mocks.botsQueueSend.mockReturnValue(submitted.promise);
    mocks.botsTurns.mockResolvedValue(ok([currentTurn]));
    mocks.botsQueueCancel.mockResolvedValue(ok(null));
    const send = useBotChatStore.getState().send(THREAD, "Cancelar esta");
    const queued = queuedOf(current());
    expect(queued).toHaveLength(1);

    await useBotChatStore
      .getState()
      .cancelQueued(THREAD, queued[0].question.id);
    expect(queuedOf(current())).toEqual([]);
    submitted.resolve(ok({ status: "queued" }));
    await send;
    expect(queuedOf(current())).toEqual([]);
  });

  it("does not erase an optimistic message before IPC acknowledges its submission", async () => {
    const submitted = deferred<ReturnType<typeof ok<{ status: "queued" }>>>();
    let turnId = "";
    mocks.botsQueueSend.mockImplementation((_bot, _thread, id: string) => {
      turnId = id;
      return submitted.promise;
    });
    const send = useBotChatStore.getState().send(THREAD, "Mensagem nova");
    await useBotChatStore.getState().load(THREAD);
    expect(texts()).toEqual(["Mensagem nova"]);

    mocks.botsConversation.mockResolvedValue(
      ok([saved(turnId, "Mensagem nova", "user")]),
    );
    submitted.resolve(ok({ status: "queued" }));
    await send;

    expect(texts()).toEqual(["Mensagem nova"]);
    expect(current().messages?.[0]?.id).toBe(turnId);
  });

  it("does not erase an optimistically queued follow-up before it is acknowledged", async () => {
    const submitted = deferred<ReturnType<typeof ok<{ status: "queued" }>>>();
    const currentTurn = turn("run", "running");
    showing([], { turns: [currentTurn], thinking: true });
    mocks.botsQueueSend.mockReturnValue(submitted.promise);
    mocks.botsTurns.mockResolvedValue(ok([currentTurn]));
    const send = useBotChatStore.getState().send(THREAD, "Em seguida");
    await useBotChatStore.getState().load(THREAD);
    const queued = queuedOf(current());
    expect(queued.map(({ question }) => question.text)).toEqual(["Em seguida"]);
    expect(texts()).toEqual([]);

    mocks.botsTurns.mockResolvedValue(ok([currentTurn, ...queued]));
    submitted.resolve(ok({ status: "queued" }));
    await send;
    expect(queuedOf(current())).toEqual(queued);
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

    const accepted = await useBotChatStore.getState().send(THREAD, "oi");

    const messages = current().messages ?? [];
    expect(messages.map((message) => message.author)).toEqual(["error"]);
    expect(current().thinking).toBe(false);
    expect(accepted).toBe(false);
  });

  it("resolves true when the backend accepts the message", async () => {
    mocks.botsQueueSend.mockResolvedValue(
      ok({ status: "answered", reply: { ok: true, text: "Olá" } }),
    );
    mocks.botsConversation.mockResolvedValue(ok([]));

    expect(await useBotChatStore.getState().send(THREAD, "oi")).toBe(true);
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

  it("keeps the kept position of a stream whose saved reply is still drawing", async () => {
    showing([saved("u1", "oi", "user")], {
      thinking: true,
      streaming: "Olá, como",
      streamingAuthor: "ada",
      streamId: 4,
    });
    mocks.botsConversation.mockResolvedValue(
      ok([saved("u1", "oi", "user"), saved("b1", "Olá, como vai", "bot")]),
    );
    mocks.botsTurns.mockResolvedValue(ok([]));
    streams.dropStream.mockClear();

    await useBotChatStore.getState().turnsChanged(THREAD);

    // The message mounts with the prefix already drawn: its position must not be forgotten.
    expect(current().draining).toEqual({ b1: 4 });
    expect(streams.dropStream).not.toHaveBeenCalledWith(`${THREAD}#4`);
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

describe("a saved message ends the stream of its author", () => {
  const CHANNEL = channelThread("sala");

  it("a direct chat's reply announced at once (a wake, an approval) ends its stream", () => {
    showing([saved("u1", "oi", "user")], {
      thinking: true,
      streaming: "Olá",
      streamingAuthor: "ada",
      streamId: 2,
    });

    useBotChatStore
      .getState()
      .added(THREAD, saved("b1", "Olá, tudo bem?", "bot"));

    expect(current().streaming).toBe("");
    expect(current().streamingAuthor).toBeNull();
    expect(current().draining).toEqual({ b1: 2 });
  });

  it("an access request card keeps the reply being written", () => {
    showing([saved("u1", "oi", "user")], {
      thinking: true,
      streaming: "Vou ver",
      streamingAuthor: "ada",
    });
    const card = {
      ...saved("c1", "Posso ler a pasta?", "bot"),
      request: {} as never,
    };

    useBotChatStore.getState().added(THREAD, card);

    expect(current().streaming).toBe("Vou ver");
    expect(current().draining).toEqual({});
  });

  it("a channel ends the stream only with the reply of the same speaker", () => {
    useBotChatStore.setState({
      threads: {
        [CHANNEL]: {
          ...threadState(),
          messages: [],
          thinking: true,
          streaming: "Pois é",
          streamingAuthor: "ana",
          streamId: 5,
        },
      },
    });
    const channel = () => useBotChatStore.getState().threads[CHANNEL];

    useBotChatStore.getState().added(CHANNEL, {
      ...saved("x1", "outra coisa", "bot"),
      speaker: "beto",
    });
    expect(channel()?.streaming).toBe("Pois é");

    useBotChatStore.getState().added(CHANNEL, {
      ...saved("x2", "Pois é, verdade.", "bot"),
      speaker: "ana",
    });
    expect(channel()?.streaming).toBe("");
    expect(channel()?.draining).toEqual({ x2: 5 });
  });
});

describe("a reply that arrives while a turn is active is drawn", () => {
  const CHANNEL = channelThread("sala");

  it("draws a final reply that came with no piece before it", async () => {
    showing([saved("u1", "oi", "user")], {
      thinking: true,
      requests: 1,
      streamId: 3,
    });
    mocks.botsConversation.mockResolvedValue(
      ok([saved("u1", "oi", "user"), saved("b1", "Olá, tudo bem?", "bot")]),
    );
    mocks.botsTurns.mockResolvedValue(ok([]));

    await useBotChatStore.getState().turnsChanged(THREAD);

    expect(current().draining).toEqual({ b1: 4 });
    expect(current().streamId).toBe(4);
    expect(current().streaming).toBe("");
  });

  it("does not draw history loaded when nothing is being written", async () => {
    showing([saved("u1", "oi", "user")]);
    mocks.botsConversation.mockResolvedValue(
      ok([saved("u1", "oi", "user"), saved("b1", "Olá", "bot")]),
    );
    mocks.botsTurns.mockResolvedValue(ok([]));

    await useBotChatStore.getState().turnsChanged(THREAD);

    expect(current().draining).toEqual({});
  });

  it("does not draw the first load of a conversation", async () => {
    useBotChatStore.setState({ threads: { [THREAD]: threadState() } });
    mocks.botsConversation.mockResolvedValue(
      ok([saved("u1", "oi", "user"), saved("b1", "Olá", "bot")]),
    );
    mocks.botsTurns.mockResolvedValue(ok([]));

    await useBotChatStore.getState().load(THREAD);

    expect(current().draining).toEqual({});
  });

  it("a stopped reply shows at once, even while the turn was active", async () => {
    showing([saved("u1", "oi", "user")], { thinking: true, requests: 1 });
    mocks.botsConversation.mockResolvedValue(
      ok([
        saved("u1", "oi", "user"),
        { ...saved("b1", "Olá", "bot"), stopped: true },
      ]),
    );
    mocks.botsTurns.mockResolvedValue(ok([]));

    await useBotChatStore.getState().turnsChanged(THREAD);

    expect(current().draining).toEqual({});
  });

  it("a channel's reply announced with no piece before it is drawn", () => {
    useBotChatStore.setState({
      threads: {
        [CHANNEL]: {
          ...threadState(),
          messages: [],
          thinking: true,
          streamId: 6,
          status: { phase: "answering", author: "ana", waiting: [] },
        },
      },
    });

    useBotChatStore.getState().added(CHANNEL, {
      ...saved("x3", "Pois é.", "bot"),
      speaker: "ana",
    });

    expect(useBotChatStore.getState().threads[CHANNEL]?.draining).toEqual({
      x3: 7,
    });
  });

  it("drops a late piece of the reply just saved, so no second bubble repeats it", async () => {
    showing([saved("u1", "oi", "user")], {
      thinking: true,
      requests: 1,
      streamId: 3,
    });
    mocks.botsConversation.mockResolvedValue(
      ok([saved("u1", "oi", "user"), saved("b1", "Olá, tudo bem?", "bot")]),
    );
    mocks.botsTurns.mockResolvedValue(ok([]));
    await useBotChatStore.getState().turnsChanged(THREAD);

    useBotChatStore.getState().delta(THREAD, "ada", " tudo bem?");

    expect(current().streaming).toBe("");
    expect(current().streamId).toBe(4);
    expect(current().draining).toEqual({ b1: 4 });
  });

  it("a wake after a saved reply streams all of its pieces, not only the first", async () => {
    showing([saved("u1", "oi", "user")], {
      thinking: true,
      requests: 1,
      streamId: 3,
    });
    mocks.botsConversation.mockResolvedValue(
      ok([saved("u1", "oi", "user"), saved("b1", "Olá, tudo bem?", "bot")]),
    );
    mocks.botsTurns.mockResolvedValue(ok([]));
    await useBotChatStore.getState().turnsChanged(THREAD);
    // The request is over: nothing writes, and the wake is not in the turns.
    mocks.botsTurns.mockResolvedValue(ok([]));
    useBotChatStore.setState({
      threads: { [THREAD]: { ...current(), thinking: false, requests: 0 } },
    });

    useBotChatStore.getState().delta(THREAD, "ada", "Oi");
    useBotChatStore.getState().delta(THREAD, "ada", ", o lembrete chegou");

    expect(current().streaming).toBe("Oi, o lembrete chegou");
    expect(current().ended).toBe(false);
    expect(current().draining).toEqual({ b1: 4 });
  });

  it("a queued turn that starts after the saved reply streams as its own reply", async () => {
    showing([saved("u1", "oi", "user")], {
      thinking: true,
      requests: 1,
      streamId: 3,
    });
    mocks.botsConversation.mockResolvedValue(
      ok([saved("u1", "oi", "user"), saved("b1", "Olá, tudo bem?", "bot")]),
    );
    mocks.botsTurns.mockResolvedValue(ok([turn("t2", "running", "segunda")]));
    await useBotChatStore.getState().turnsChanged(THREAD);

    useBotChatStore.getState().delta(THREAD, "ada", "Segunda");

    expect(current().streaming).toBe("Segunda");
    expect(current().draining).toEqual({ b1: 4 });
  });
});

describe("deciding an access request", () => {
  const ASK = "pedido-1";
  const REPLY = { ok: true, text: "" };

  /** A bot's request in the conversation, as the backend saves it. */
  function asked(request: Partial<AccessRequest>): ChatMessage {
    return {
      ...saved(ASK, "Motivo da mudança", "bot"),
      request: {
        kind: "configuration",
        items: [],
        repoId: null,
        state: "pending",
        ...request,
      } as AccessRequest,
    };
  }

  /** The conversation as the backend reads it again after the decision: the request answered. */
  function answeredAs(state: "approved" | "denied"): ChatMessage[] {
    return [{ ...asked({ state }) }];
  }

  beforeEach(() => {
    resetMocks();
    showing([]);
  });

  it("approves a configuration change once, reads the conversation again, and writes no reply itself", async () => {
    showing([
      asked({
        configuration: { operation: "updateInstructions", instructions: "x" },
      }),
    ]);
    mocks.botsApproveAccess.mockResolvedValue(ok(REPLY));
    mocks.botsConversation.mockResolvedValue(
      ok(
        answeredAs("approved").map((message) => ({
          ...message,
          request: {
            ...message.request!,
            configuration: {
              operation: "updateInstructions",
              instructions: "x",
            },
          },
        })),
      ),
    );

    await useBotChatStore.getState().decideAccess(THREAD, "ada", ASK, true);

    expect(mocks.botsApproveAccess).toHaveBeenCalledTimes(1);
    expect(mocks.botsApproveAccess).toHaveBeenCalledWith("ada", "t1", ASK);
    expect(mocks.botsDenyAccess).not.toHaveBeenCalled();
    expect(mocks.botsConversation).toHaveBeenCalled();
    expect(current().thinking).toBe(false);
    expect(current().deciding).toEqual({});
    expect(current().messages?.[0]?.request?.state).toBe("approved");
  });

  it("ignores a second decision while the first one is in flight", async () => {
    showing([
      asked({
        configuration: {
          operation: "createBot",
          name: "Ana",
          instructions: "x",
        },
      }),
    ]);
    let finish!: (value: unknown) => void;
    mocks.botsApproveAccess.mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );

    const first = useBotChatStore
      .getState()
      .decideAccess(THREAD, "ada", ASK, true);
    const second = useBotChatStore
      .getState()
      .decideAccess(THREAD, "ada", ASK, true);
    await second;

    expect(current().deciding).toEqual({ [ASK]: true });
    expect(mocks.botsApproveAccess).toHaveBeenCalledTimes(1);

    finish(ok(REPLY));
    await first;
    expect(current().deciding).toEqual({});
  });

  it("does not send a decision for a request already answered", async () => {
    showing([asked({ state: "denied" })]);

    await useBotChatStore.getState().decideAccess(THREAD, "ada", ASK, true);

    expect(mocks.botsApproveAccess).not.toHaveBeenCalled();
    expect(mocks.botsDenyAccess).not.toHaveBeenCalled();
  });

  it("refuses a configuration change through the deny command, without approving it", async () => {
    showing([
      asked({
        configuration: {
          operation: "addMcpUrl",
          name: "docs",
          url: "https://a.test/mcp",
        },
      }),
    ]);
    mocks.botsDenyAccess.mockResolvedValue(ok(null));

    await useBotChatStore.getState().decideAccess(THREAD, "ada", ASK, false);

    expect(mocks.botsDenyAccess).toHaveBeenCalledWith("ada", "t1", ASK);
    expect(mocks.botsApproveAccess).not.toHaveBeenCalled();
    expect(current().deciding).toEqual({});
  });

  it("a failed approval clears the decision, so the person can try again", async () => {
    showing([
      asked({
        configuration: { operation: "updateInstructions", instructions: "x" },
      }),
    ]);
    mocks.botsApproveAccess
      .mockResolvedValueOnce({
        status: "error",
        error: { kind: "unknownRequest", message: "sem pedido" },
      })
      .mockResolvedValueOnce(ok(REPLY));

    await expect(
      useBotChatStore.getState().decideAccess(THREAD, "ada", ASK, true),
    ).rejects.toThrow("sem pedido");
    expect(current().deciding).toEqual({});

    await useBotChatStore.getState().decideAccess(THREAD, "ada", ASK, true);
    expect(mocks.botsApproveAccess).toHaveBeenCalledTimes(2);
  });

  it("a request without the configuration field, as older history saved it, is approved as a project", async () => {
    showing([
      {
        ...saved(ASK, "Quero ler o projeto", "bot"),
        request: {
          kind: "project",
          items: ["lynx"],
          repoId: "r1",
          state: "pending",
        } as AccessRequest,
      },
    ]);
    let writingDuringCall = false;
    mocks.botsApproveAccess.mockImplementation(async () => {
      writingDuringCall = current().thinking;
      return ok(REPLY);
    });

    await useBotChatStore.getState().decideAccess(THREAD, "ada", ASK, true);

    expect(writingDuringCall).toBe(true);
    expect(current().thinking).toBe(false);
  });

  it("does not approve a request before its reply drains, then approves without interrupting another turn", async () => {
    showing([asked({ kind: "project", afterReply: "reply" })]);
    useBotChatStore.getState().delta(THREAD, "ada", "Previous answer...");
    useBotChatStore
      .getState()
      .added(THREAD, saved("reply", "Previous answer ends", "bot"));

    expect(current().draining.reply).toBeDefined();
    await useBotChatStore.getState().decideAccess(THREAD, "ada", ASK, true);
    expect(mocks.botsApproveAccess).not.toHaveBeenCalled();

    useBotChatStore.getState().settled(THREAD, "reply");
    mocks.botsTurns.mockResolvedValue(ok([turn("t2", "running", "Next task")]));
    await useBotChatStore.getState().turnsChanged(THREAD);
    useBotChatStore.getState().delta(THREAD, "ada", "Next answer...");
    mocks.botsApproveAccess.mockResolvedValue(ok(REPLY));
    mocks.botsConversation.mockResolvedValue(
      ok([asked({ kind: "project", state: "approved" })]),
    );

    await useBotChatStore.getState().decideAccess(THREAD, "ada", ASK, true);

    expect(mocks.botsApproveAccess).toHaveBeenCalledWith("ada", "t1", ASK);
    expect(current().streaming).toBe("Next answer...");
    expect(current().messages?.[0]?.request?.state).toBe("approved");
  });

  it("a configuration change's approval is followed by the bot's wake, which streams in the thread", async () => {
    showing([
      asked({
        configuration: { operation: "updateInstructions", instructions: "x" },
      }),
    ]);
    mocks.botsApproveAccess.mockResolvedValue(ok(REPLY));

    await useBotChatStore.getState().decideAccess(THREAD, "ada", ASK, true);
    useBotChatStore.getState().delta(THREAD, "ada", "Pronto");

    expect(current().streaming).toBe("Pronto");
    expect(current().thinking).toBe(true);
  });
});

describe("reopening the history", () => {
  beforeEach(() => {
    useBotChatStore.getState().forget(THREAD);
    resetMocks();
    mocks.botsConversationPage.mockResolvedValue(historyPage([]));
  });

  const historyPage = (messages: ChatMessage[]) =>
    ok({ messages, olderCursor: null, newerCursor: null, pendingRequests: [] });

  it("starts one request across concurrent opens and reuses it on a warm return", async () => {
    const read = deferred<ReturnType<typeof historyPage>>();
    mocks.botsConversationPage.mockReturnValue(read.promise);
    const store = useBotChatStore.getState();
    const opening = store.ensureHistory(THREAD);
    expect(store.ensureHistory(THREAD)).toBe(opening);
    read.resolve(historyPage([saved("one", "Primeira", "user")]));
    await opening;
    store.added(THREAD, saved("two", "Mais recente", "user"));
    await store.ensureHistory(THREAD);
    expect(texts()).toEqual(["Primeira", "Mais recente"]);
    expect(mocks.botsConversationPage).toHaveBeenCalledTimes(1);
    expect(mocks.botsTurns).toHaveBeenCalledTimes(1);
  });

  it("reads saved history when events have only supplied a partial snapshot", async () => {
    const store = useBotChatStore.getState();
    store.added(THREAD, saved("live", "Mensagem ao vivo", "user"));
    mocks.botsConversationPage.mockResolvedValue(
      historyPage([saved("first", "Histórico", "user")]),
    );
    await store.ensureHistory(THREAD);
    expect(texts()).toEqual(["Histórico", "Mensagem ao vivo"]);
  });

  it("replaces an optimistic caption before a reply that arrived during the save", async () => {
    const store = useBotChatStore.getState();
    await store.ensureHistory(THREAD);
    const accepted = deferred<ReturnType<typeof ok<{ status: string }>>>();
    mocks.botsSendImage.mockReturnValue(accepted.promise);
    const sending = store.send(THREAD, "Review screenshot", {
      name: "test.png",
      data: "data",
    });
    const turn = mocks.botsSendImage.mock.calls[0][2] as string;
    const reply = saved("image-from-bot", "", "bot");
    store.added(THREAD, reply);
    mocks.botsConversationPage.mockResolvedValue(
      historyPage([saved(turn, "Review screenshot", "user"), reply]),
    );
    await store.turnsChanged(THREAD);
    expect(texts()).toEqual(["Review screenshot", ""]);
    accepted.resolve(ok({ status: "answered" }));
    await sending;
  });

  it("retries if the first read failed", async () => {
    mocks.botsConversationPage.mockRejectedValueOnce(new Error("bad disk"));
    const store = useBotChatStore.getState();
    await expect(store.ensureHistory(THREAD)).rejects.toThrow("bad disk");
    await store.ensureHistory(THREAD);
    expect(mocks.botsConversationPage).toHaveBeenCalledTimes(2);
  });
});
