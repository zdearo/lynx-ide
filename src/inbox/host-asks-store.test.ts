import { describe, expect, it } from "vitest";

import { pairId, pairOf } from "@/chat/chat-transcript";
import { hostAskPlace } from "@/inbox/host-asks-store";

const ask = (session: string) => ({
  id: "a",
  session,
  projectId: "p",
  projectName: "project",
  reason: "",
});

describe("a host's bots on screen", () => {
  it("names where a request waits", () => {
    expect(hostAskPlace("ada@h", ask("bot:ada:main"))).toEqual({
      bot: "ada@h",
      chat: "bot:ada@h:main",
    });
    expect(hostAskPlace("ada@h", ask("bot:ada:ch-dev"))).toEqual({
      bot: "ada@h",
      chat: "channel:dev@h",
      session: "ch-dev",
    });
  });

  it("keeps the host on a private conversation and its bots", () => {
    expect(pairId(["bento@h", "ada@h"])).toBe("dm.ada.bento@h");
    expect(pairOf("dm.ada.bento@h")).toEqual(["ada@h", "bento@h"]);
    expect(pairOf("dm.ada.bento")).toEqual(["ada", "bento"]);
    expect(pairOf("dev@h")).toBeUndefined();
  });

  it("names a pair and a channel that join machines", () => {
    expect(pairId(["bento@h", "ada"])).toBe("dm.ada.bento+h");
    expect(pairOf("dm.ada.bento+h")).toEqual(["ada", "bento@h"]);
    expect(pairId(["bento@i", "ada@h"])).toBe("dm.ada+h.bento+i");
    expect(hostAskPlace("ada@h", ask("bot:ada:ch-desk.dev"))).toEqual({
      bot: "ada@h",
      chat: "channel:dev",
      session: "ch-desk.dev",
    });
  });
});
