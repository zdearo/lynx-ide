import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import type { TurnRecord } from "@/bindings";
import { InterruptedNotice, QueuedTurns } from "@/bots/TurnNotices";
import { copy } from "@/ui-copy";

const queued = (id: string, text: string): TurnRecord => ({
  question: { id, author: "user", text, at: 1, speaker: null },
  state: "queued",
});

describe("InterruptedNotice", () => {
  it("says the answer was interrupted and offers to try again", () => {
    const markup = renderToStaticMarkup(
      createElement(InterruptedNotice, { onRetry: () => undefined }),
    );

    expect(markup).toContain(copy.bots.chat.interrupted);
    expect(markup).toContain(copy.bots.chat.tryAgain);
  });
});

describe("QueuedTurns", () => {
  it("lists each waiting message with its own cancel, in the order it was queued", () => {
    const markup = renderToStaticMarkup(
      createElement(QueuedTurns, {
        turns: [queued("a", "primeira"), queued("b", "segunda")],
        canSend: false,
        onCancel: () => undefined,
        onSend: () => undefined,
      }),
    );

    expect(markup.indexOf("primeira")).toBeLessThan(markup.indexOf("segunda"));
    expect(markup.split(copy.bots.chat.cancelQueued).length - 1).toBe(2);
  });

  it("offers to send the queue only when nothing is being written", () => {
    const props = {
      turns: [queued("a", "primeira")],
      onCancel: () => undefined,
      onSend: () => undefined,
    };

    const writing = renderToStaticMarkup(
      createElement(QueuedTurns, { ...props, canSend: false }),
    );
    const idle = renderToStaticMarkup(
      createElement(QueuedTurns, { ...props, canSend: true }),
    );

    expect(writing).not.toContain(copy.bots.chat.sendQueued);
    expect(idle).toContain(copy.bots.chat.sendQueued);
  });

  it("does not call anything while it is only shown", () => {
    const onCancel = vi.fn();
    renderToStaticMarkup(
      createElement(QueuedTurns, {
        turns: [queued("a", "primeira")],
        canSend: true,
        onCancel,
        onSend: () => undefined,
      }),
    );

    expect(onCancel).not.toHaveBeenCalled();
  });
});
