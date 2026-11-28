import { describe, expect, it } from "vitest";

import {
  channelOriginOf,
  channelOriginsOf,
  threadOrigin,
} from "@/bots/bot-origin";

const THREAD = "3f2a9c1e7b4d4e8a9c0f1a2b3c4d5e6f";

describe("threadOrigin", () => {
  it("names a thread of a bot the way the backend does", () => {
    expect(threadOrigin("docs", THREAD)).toBe(`bot:docs:${THREAD}`);
  });

  it("refuses an id the backend does not give, so a thread never takes a channel's name", () => {
    expect(threadOrigin("docs", "ch-dev")).toBeNull();
    expect(threadOrigin("docs", "thread-1")).toBeNull();
    expect(threadOrigin("Docs", THREAD)).toBeNull();
    expect(threadOrigin("docs:x", THREAD)).toBeNull();
  });
});

describe("channelOriginOf", () => {
  it("names a bot's turns in a channel in the channel's own namespace", () => {
    expect(channelOriginOf("docs", "dev")).toBe("bot:docs:ch-dev");
  });

  it("refuses ids that are not slugs", () => {
    expect(channelOriginOf("", "dev")).toBeNull();
    expect(channelOriginOf("docs", "Dev Team")).toBeNull();
    expect(channelOriginOf("docs", "dev:thread")).toBeNull();
  });
});

describe("channelOriginsOf", () => {
  it("gives one origin per distinct member bot, in the channel's order", () => {
    expect(channelOriginsOf("dev", ["docs", "ada", "docs"])).toEqual([
      "bot:docs:ch-dev",
      "bot:ada:ch-dev",
    ]);
  });

  it("drops a member that is not a valid bot id", () => {
    expect(channelOriginsOf("dev", ["docs", "", "Bad Id"])).toEqual([
      "bot:docs:ch-dev",
    ]);
  });

  it("never yields a thread's origin: the two namespaces stay apart", () => {
    const channel = channelOriginsOf("dev", ["docs"]);
    expect(channel).not.toContain(`bot:docs:${THREAD}`);
    expect(channel.every((origin) => origin.includes(":ch-"))).toBe(true);
  });
});
