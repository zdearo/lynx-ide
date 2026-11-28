import { describe, expect, it } from "vitest";

import { IpcRequestError } from "@/lib/ipc-result";
import { turnErrorText } from "@/bots/turn-errors";
import { copy } from "@/ui-copy";

const refused = (kind: "turnNotQueued" | "turnNotInterrupted" | "invalidBot") =>
  new IpcRequestError({ kind, message: "the backend's English message" });

describe("turnErrorText", () => {
  it("says a queued message that already started cannot be cancelled, whatever the backend wrote", () => {
    expect(turnErrorText(refused("turnNotQueued"), "fallback")).toBe(
      copy.bots.chat.notQueued,
    );
  });

  it("says a retry of a turn that was not interrupted was refused", () => {
    expect(turnErrorText(refused("turnNotInterrupted"), "fallback")).toBe(
      copy.bots.chat.notInterrupted,
    );
  });

  it("keeps the fallback for any other refusal and for errors that are not from the backend", () => {
    expect(turnErrorText(refused("invalidBot"), "fallback")).toBe("fallback");
    expect(turnErrorText(new Error("boom"), "fallback")).toBe("fallback");
  });
});
