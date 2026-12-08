import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { queueTerminalFrame } from "@/terminal/terminal-frame-queue";
import { createTerminalViewport } from "@/terminal/terminal-viewport";
import { terminalReveal } from "@/terminal/terminal-reveal";

describe("terminal reveal tickets", () => {
  let frames: FrameRequestCallback[];
  beforeEach(() => {
    frames = [];
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
      frames.push(callback);
      return frames.length;
    });
  });
  function tick() {
    const pending = frames.splice(0);
    expect(pending.length).toBeLessThanOrEqual(1);
    pending.forEach((run) => run(0));
  }
  afterEach(() => {
    while (frames.length) tick();
    vi.unstubAllGlobals();
  });

  function ticket(attach: () => void, warm = true) {
    return terminalReveal({
      isWarm: () => warm,
      waitForFonts: () => Promise.resolve(),
      attach,
    });
  }

  it("attaches the selected warm terminal immediately, then spreads the batch over frames", () => {
    const seen: string[] = [];
    ticket(() => seen.push("side 1")).update(true, false);
    ticket(() => seen.push("side 2")).update(true, false);
    ticket(() => seen.push("selected")).update(true, true);
    expect(seen).toEqual(["selected"]);
    tick();
    expect(seen).toEqual(["selected", "side 1"]);
    tick();
    expect(seen).toEqual(["selected", "side 1", "side 2"]);
  });

  it("defers off-screen work, cancels on hide, and does not attach twice after becoming visible", () => {
    const attach = vi.fn();
    const view = ticket(attach);
    view.update(false, false);
    expect(frames).toHaveLength(0);
    view.update(true, false);
    view.update(false, false);
    tick();
    expect(attach).not.toHaveBeenCalled();
    view.update(true, false);
    tick();
    view.update(false, false);
    view.update(true, true);
    expect(attach).toHaveBeenCalledTimes(1);
  });

  it("promotes a focused card without leaving another job for the same host", () => {
    const attach = vi.fn();
    const view = ticket(attach);
    view.update(true, false);
    view.update(true, true);
    expect(attach).toHaveBeenCalledTimes(1);
    tick();
    expect(attach).toHaveBeenCalledTimes(1);
  });

  it("does not attach after close while fonts load", async () => {
    const attach = vi.fn();
    let ready!: () => void;
    const view = terminalReveal({
      isWarm: () => false,
      waitForFonts: () => new Promise<void>((resolve) => (ready = resolve)),
      attach,
    });
    view.update(true, true);
    view.dispose();
    ready();
    await Promise.resolve();
    tick();
    expect(attach).not.toHaveBeenCalled();
  });

  it("can reveal the picked terminal during movement, but cancels an unseen one", async () => {
    const viewport = createTerminalViewport();
    const passive = vi.fn();
    const picked = vi.fn();
    const fallback = vi.fn();
    const create = (attach: () => void, settled: () => boolean) =>
      terminalReveal({
        isWarm: () => false,
        waitForFonts: () => Promise.resolve(),
        attach,
        viewportSettled: settled,
      });

    viewport.update({ x: 0, y: 0, zoom: 1 });
    viewport.update({ x: 50, y: 0, zoom: 1 });
    const offscreen = create(passive, viewport.settled);
    offscreen.update(true, false);
    const selected = create(picked, viewport.settled);
    selected.update(true, false);
    create(fallback, () => true).update(true, false);
    await Promise.resolve();
    offscreen.update(false, false);
    selected.update(true, true);

    tick();
    tick();
    expect(picked).toHaveBeenCalledOnce();
    expect(fallback).toHaveBeenCalledOnce();
    viewport.reset();
    tick();
    expect(passive).not.toHaveBeenCalled();
  });

  it("does not let a cancelled batch or background work delay fresh input", async () => {
    const seen: string[] = [];
    const stale = Array.from({ length: 24 }, () =>
      ticket(() => seen.push("stale")),
    );
    for (const view of stale) view.update(true, false);
    queueTerminalFrame(() => seen.push("GPU"));
    for (const view of stale) view.dispose();
    ticket(() => seen.push("input"), false).update(true, true);
    await Promise.resolve();
    tick();
    expect(seen).toEqual(["input"]);
    tick();
    expect(seen).toEqual(["input", "GPU"]);
  });
});
