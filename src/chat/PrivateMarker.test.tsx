import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { PrivateMarker } from "@/chat/PrivateMarker";
import { copy } from "@/ui-copy";

const render = (sent: boolean) =>
  renderToStaticMarkup(
    createElement(PrivateMarker, {
      over: "bot:lead:",
      bot: "lead",
      peer: "scout",
      sent,
    }),
  );

describe("PrivateMarker", () => {
  it("says the direction in its accessible name, not only with the arrow", () => {
    const { sent, received } = copy.bots.private;
    expect(render(true)).toContain(`aria-label="${sent("lead", "scout")}"`);
    expect(render(false)).toContain(
      `aria-label="${received("lead", "scout")}"`,
    );
  });
});
