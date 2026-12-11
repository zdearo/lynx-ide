import { describe, expect, it, vi } from "vitest";

import { TerminalWriteQueue } from "@/terminal/terminal-write-queue";

// A terminal that parses when the test says so: `parsed` holds the callbacks of the writes still waiting for it.
function parsingTerminal() {
  const written: Array<string | Uint8Array> = [];
  const parsed: Array<() => void> = [];
  const write = (data: string | Uint8Array, done: () => void) => {
    written.push(data);
    parsed.push(done);
  };
  return { written, parsed, write };
}

// Frames run when the test runs them: `frames` holds the work waiting for the next one.
function framesByHand() {
  const frames: Array<() => void> = [];
  const schedule = (run: () => void) => {
    frames.push(run);
    return () => {};
  };
  return { frames, schedule };
}

describe("TerminalWriteQueue", () => {
  it("writes a live write at once without a frame, even while an earlier write is still being parsed", () => {
    const terminal = parsingTerminal();
    const frames = framesByHand();
    const queue = new TerminalWriteQueue(terminal.write, frames.schedule);
    const first = Uint8Array.of(1);
    const second = Uint8Array.of(2);
    const firstDone = vi.fn();
    const secondDone = vi.fn();

    queue.push(first, firstDone);
    expect(terminal.written).toEqual([first]);
    expect(terminal.written[0]).toBe(first);
    expect(frames.frames).toHaveLength(0);

    queue.push(second, secondDone);
    expect(terminal.written[1]).toBe(second);
    expect(frames.frames).toHaveLength(0);
    expect(firstDone).not.toHaveBeenCalled();
    expect(secondDone).not.toHaveBeenCalled();

    terminal.parsed.shift()?.();
    expect(firstDone).toHaveBeenCalledOnce();
    expect(secondDone).not.toHaveBeenCalled();
    terminal.parsed.shift()?.();
    expect(secondDone).toHaveBeenCalledOnce();
  });

  it("holds live writes behind a replay, then writes them together without a frame once it is parsed", () => {
    const terminal = parsingTerminal();
    const replay = framesByHand();
    const queue = new TerminalWriteQueue(terminal.write, replay.schedule);

    queue.push("history", undefined, true);
    queue.push("a");
    queue.push("b");
    expect(terminal.written).toEqual([]);
    expect(replay.frames).toHaveLength(1);

    replay.frames.shift()?.();
    expect(terminal.written).toEqual(["history"]);

    queue.push("c");
    expect(terminal.written).toEqual(["history"]);

    terminal.parsed.shift()?.();
    expect(terminal.written).toEqual(["history", "a", "b", "c"]);
    expect(replay.frames).toHaveLength(0);
  });

  it("fires done callbacks in order, each after its own data is parsed", () => {
    const terminal = parsingTerminal();
    const replay = framesByHand();
    const queue = new TerminalWriteQueue(terminal.write, replay.schedule);
    const order: string[] = [];

    queue.push("history", () => order.push("replay"), true);
    queue.push("a", () => order.push("a"));
    queue.push("b", () => order.push("b"));

    replay.frames.shift()?.();
    expect(order).toEqual([]);

    terminal.parsed.shift()?.();
    expect(terminal.written).toEqual(["history", "a", "b"]);
    expect(order).toEqual(["replay"]);

    terminal.parsed.shift()?.();
    expect(order).toEqual(["replay", "a"]);
    terminal.parsed.shift()?.();
    expect(order).toEqual(["replay", "a", "b"]);
  });

  it("drops pending writes when cleared and lets the one in progress finish", () => {
    const terminal = parsingTerminal();
    const frames = framesByHand();
    const queue = new TerminalWriteQueue(terminal.write, frames.schedule);
    const done = vi.fn();

    queue.push("history", done, true);
    frames.frames.shift()?.();
    expect(terminal.written).toEqual(["history"]);

    queue.push("live");
    queue.push("next replay", undefined, true);
    queue.clear();

    terminal.parsed.shift()?.();
    expect(terminal.written).toEqual(["history"]);
    expect(done).toHaveBeenCalledOnce();
    expect(frames.frames).toHaveLength(0);
  });

  it("writes replay pieces one per frame, each after the previous one is parsed", () => {
    const terminal = parsingTerminal();
    const frames = framesByHand();
    const queue = new TerminalWriteQueue(terminal.write, frames.schedule);

    queue.push("a", undefined, true);
    queue.push("b", undefined, true);
    queue.push("c", undefined, true);

    frames.frames.shift()?.();
    expect(terminal.written).toEqual(["a"]);

    terminal.parsed.shift()?.();
    expect(terminal.written).toEqual(["a"]);
    expect(frames.frames).toHaveLength(1);

    frames.frames.shift()?.();
    expect(terminal.written).toEqual(["a", "b"]);

    terminal.parsed.shift()?.();
    frames.frames.shift()?.();
    expect(terminal.written).toEqual(["a", "b", "c"]);
  });

  it("writes replay pieces one at a time when the scheduler runs at once", () => {
    const terminal = parsingTerminal();
    const queue = new TerminalWriteQueue(terminal.write, (run) => {
      run();
      return () => {};
    });

    queue.push("a", undefined, true);
    queue.push("b", undefined, true);
    queue.push("c", undefined, true);
    expect(terminal.written).toEqual(["a"]);

    terminal.parsed.shift()?.();
    expect(terminal.written).toEqual(["a", "b"]);
    terminal.parsed.shift()?.();
    expect(terminal.written).toEqual(["a", "b", "c"]);
  });
});
