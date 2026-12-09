import { describe, expect, it, vi } from "vitest";

import { createBotDraftCache } from "@/bots/bot-draft-store";

describe("conversation draft cache", () => {
  it("keeps separate drafts for threads of the same bot and channels", () => {
    const drafts = createBotDraftCache();
    drafts.write("bot:lead:one", "first thread");
    drafts.write("bot:lead:two", "second thread");
    drafts.write("channel:lead", "channel");
    expect(drafts.read("bot:lead:one")).toBe("first thread");
    expect(drafts.read("bot:lead:two")).toBe("second thread");
    expect(drafts.read("channel:lead")).toBe("channel");
  });

  it("shares the same draft with another view and remembers it after both close", () => {
    const drafts = createBotDraftCache();
    const direct = vi.fn();
    const team = vi.fn();
    const other = vi.fn();
    const endDirect = drafts.subscribe("bot:lead:one", direct);
    const endTeam = drafts.subscribe("bot:lead:one", team);
    drafts.subscribe("bot:lead:two", other);

    drafts.write("bot:lead:one", "still composing");
    expect(direct).toHaveBeenCalledOnce();
    expect(team).toHaveBeenCalledOnce();
    expect(other).not.toHaveBeenCalled();
    endDirect();
    endTeam();
    expect(drafts.read("bot:lead:one")).toBe("still composing");

    drafts.write("bot:lead:one", "next view");
    expect(direct).toHaveBeenCalledOnce();
    expect(team).toHaveBeenCalledOnce();
  });

  it("does not erase edits made to a submitted draft from another view", () => {
    const drafts = createBotDraftCache();
    drafts.write("bot:lead:one", " submitted ");
    const submitted = drafts.read("bot:lead:one");
    drafts.write("bot:lead:one", "next draft");
    drafts.clearIfUnchanged("bot:lead:one", submitted);
    expect(drafts.read("bot:lead:one")).toBe("next draft");
    drafts.clearIfUnchanged("bot:lead:one", "next draft");
    expect(drafts.read("bot:lead:one")).toBe("");
  });

  it("keeps a bounded set of the most recently edited drafts", () => {
    const drafts = createBotDraftCache(2, 60);
    drafts.write("old", "one");
    drafts.write("new", "two");
    drafts.write("old", "updated one");
    drafts.write("newest", "three");
    expect(drafts.read("old")).toBe("updated one");
    expect(drafts.read("newest")).toBe("three");
    expect(drafts.read("new")).toBe("");
  });

  it("frees older drafts to stay within the budget without truncating the current one", () => {
    const drafts = createBotDraftCache(64, 7);
    drafts.write("one", "first");
    const listener = vi.fn();
    drafts.subscribe("one", listener);
    drafts.write("two", "too long but untouched");
    expect(drafts.read("one")).toBe("");
    expect(listener).toHaveBeenCalledOnce();
    expect(drafts.read("two")).toBe("too long but untouched");
  });
});
