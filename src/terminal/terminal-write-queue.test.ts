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
  it("joins already queued live bytes in order, including a character split across chunks", () => {
    const terminal = parsingTerminal();
    const frames = framesByHand();
    const queue = new TerminalWriteQueue(terminal.write, frames.schedule);
    const bytes = new TextEncoder().encode("\x1b[32m🐾\x1b[0m");

    queue.push(bytes.subarray(0, 7));
    queue.push(bytes.subarray(7));
    expect(frames.frames).toHaveLength(1);
    frames.frames.shift()?.();

    expect(terminal.written).toEqual([bytes]);
    terminal.parsed.shift()?.();
    expect(frames.frames).toHaveLength(0);
  });

  it("limits combined writes to 64 KiB and forwards an oversized input intact", () => {
    const terminal = parsingTerminal();
    const frames = framesByHand();
    const queue = new TerminalWriteQueue(terminal.write, frames.schedule);
    const half = new Uint8Array(32 * 1024).fill(1);
    const remainder = Uint8Array.of(2);
    const oversized = new Uint8Array(64 * 1024 + 1);

    for (const data of [half, half, remainder, oversized]) queue.push(data);
    frames.frames.shift()?.();
    expect(terminal.written).toHaveLength(1);
    expect(terminal.written[0]).toHaveLength(64 * 1024);

    terminal.parsed.shift()?.();
    frames.frames.shift()?.();
    expect(terminal.written[1]).toBe(remainder);

    terminal.parsed.shift()?.();
    frames.frames.shift()?.();
    expect(terminal.written[2]).toBe(oversized);
  });

  it("keeps replay, callbacks, and text writes separate from adjacent live bytes", () => {
    const terminal = parsingTerminal();
    const live = framesByHand();
    const replay = framesByHand();
    const queue = new TerminalWriteQueue(
      terminal.write,
      live.schedule,
      replay.schedule,
    );
    const first = Uint8Array.of(1);
    const history = Uint8Array.of(2);
    const afterHistory = Uint8Array.of(3);
    const withCallback = Uint8Array.of(4);
    const afterCallback = Uint8Array.of(5);
    const last = Uint8Array.of(6);
    const liveDone = vi.fn();

    queue.push(first);
    queue.push(history, undefined, true);
    queue.push(afterHistory);
    queue.push(withCallback, liveDone);
    queue.push(afterCallback);
    queue.push("exit");
    queue.push(last);

    live.frames.shift()?.();
    expect(terminal.written).toEqual([first]);
    terminal.parsed.shift()?.();
    replay.frames.shift()?.();
    expect(terminal.written).toEqual([first, history]);
    terminal.parsed.shift()?.();

    live.frames.shift()?.();
    expect(terminal.written[2]).toBe(afterHistory);
    terminal.parsed.shift()?.();
    live.frames.shift()?.();
    expect(terminal.written[3]).toBe(withCallback);
    expect(liveDone).not.toHaveBeenCalled();
    terminal.parsed.shift()?.();
    expect(liveDone).toHaveBeenCalledOnce();
    for (const data of [afterCallback, "exit", last]) {
      live.frames.shift()?.();
      expect(terminal.written.at(-1)).toBe(data);
      terminal.parsed.shift()?.();
    }
  });

  it("starts each write only once the one before it has been parsed", () => {
    const terminal = parsingTerminal();
    const queue = new TerminalWriteQueue(terminal.write, (run) => {
      run();
      return () => {};
    });

    queue.push("a");
    queue.push("b");
    queue.push("c");
    expect(terminal.written).toEqual(["a"]);

    terminal.parsed.shift()?.();
    expect(terminal.written).toEqual(["a", "b"]);
    terminal.parsed.shift()?.();
    expect(terminal.written).toEqual(["a", "b", "c"]);
  });

  it("calls each write's done once the terminal has parsed it", () => {
    const terminal = parsingTerminal();
    const queue = new TerminalWriteQueue(terminal.write, (run) => {
      run();
      return () => {};
    });
    const done = vi.fn();

    queue.push("a", done);
    expect(done).not.toHaveBeenCalled();
    terminal.parsed.shift()?.();
    expect(done).toHaveBeenCalledOnce();
  });

  it("drops the writes that have not started when cleared, and lets the one in progress finish", () => {
    const terminal = parsingTerminal();
    const queue = new TerminalWriteQueue(terminal.write, (run) => {
      run();
      return () => {};
    });

    queue.push("a");
    queue.push("b");
    queue.clear();
    terminal.parsed.shift()?.();

    expect(terminal.written).toEqual(["a"]);
  });

  it("starts the next write in a later frame, not in the one where the last was parsed", () => {
    const terminal = parsingTerminal();
    const frames = framesByHand();
    const queue = new TerminalWriteQueue(terminal.write, frames.schedule);

    queue.push("a");
    queue.push("b");
    frames.frames.shift()?.();
    expect(terminal.written).toEqual(["a"]);

    terminal.parsed.shift()?.();
    expect(terminal.written).toEqual(["a"]);
    frames.frames.shift()?.();
    expect(terminal.written).toEqual(["a", "b"]);
  });

  it("can schedule replay globally without throttling subsequent live writes", () => {
    const terminal = parsingTerminal();
    const live = framesByHand();
    const replay = framesByHand();
    const queue = new TerminalWriteQueue(
      terminal.write,
      live.schedule,
      replay.schedule,
    );
    queue.push("history", undefined, true);
    queue.push("live");
    expect(live.frames).toHaveLength(0);

    replay.frames.shift()?.();
    expect(terminal.written).toEqual(["history"]);
    terminal.parsed.shift()?.();
    live.frames.shift()?.();
    expect(terminal.written).toEqual(["history", "live"]);
  });

  it("writes in order, one per frame, each once the terminal has parsed the one before", () => {
    const terminal = parsingTerminal();
    const frames = framesByHand();
    const queue = new TerminalWriteQueue(terminal.write, frames.schedule);

    queue.push("a");
    queue.push("b");
    queue.push("c");
    frames.frames.shift()?.();
    expect(terminal.written).toEqual(["a"]);

    terminal.parsed.shift()?.();
    expect(terminal.written).toEqual(["a"]);
    frames.frames.shift()?.();
    expect(terminal.written).toEqual(["a", "b"]);

    terminal.parsed.shift()?.();
    frames.frames.shift()?.();
    expect(terminal.written).toEqual(["a", "b", "c"]);
  });
});
