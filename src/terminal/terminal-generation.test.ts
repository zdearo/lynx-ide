import { describe, expect, it } from "vitest";

import {
  snapshotGeneration,
  TerminalGenerations,
} from "@/terminal/terminal-generation";

describe("terminal attachment generations", () => {
  it("accepts a newer generation and drops a late snapshot from an older one", () => {
    const generations = new TerminalGenerations();
    expect(generations.accept("s", 2)).toBe(true);
    expect(generations.current("s")).toBe(2);

    expect(generations.accept("s", 1)).toBe(false);
    expect(generations.current("s")).toBe(2);

    expect(generations.accept("s", 3)).toBe(true);
    expect(generations.current("s")).toBe(3);
  });

  it("keeps each session's generation independent and forgets removed sessions", () => {
    const generations = new TerminalGenerations();
    generations.accept("a", 4);
    generations.accept("b", 1);

    expect(generations.accept("b", 2)).toBe(true);
    expect(generations.current("a")).toBe(4);

    generations.retain(new Set(["a"]));
    expect(generations.current("b")).toBeUndefined();
    generations.forget("a");
    expect(generations.current("a")).toBeUndefined();
  });

  it("treats a snapshot from a backend without generations as generation zero", () => {
    expect(snapshotGeneration({ generation: 0 })).toBe(0);
    expect(snapshotGeneration({ generation: 7 })).toBe(7);
    expect(snapshotGeneration({})).toBe(0);
    expect(snapshotGeneration({ generation: undefined })).toBe(0);
  });
});
