import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { BotReplyContent } from "@/bots/generated-ui/BotReplyContent";

const reply = (state: "complete" | "streaming") =>
  renderToStaticMarkup(
    createElement(BotReplyContent, {
      text: "Clima:\n\n```lynx-widget\n<title>Araras</title><script>x()</script><b>30</b>\n```",
      state,
    }),
  );

describe("a lynx-widget block", () => {
  it("is drawn in a frame of its own that runs only the Lynx script", () => {
    const html = reply("complete");
    expect(html).toContain('sandbox="allow-scripts"');
    expect(html).not.toContain("allow-same-origin");
    expect(html).toContain("script-src &#x27;nonce-");
    expect(html).toContain("default-src &#x27;none&#x27;");
    expect(html).toContain('title="Araras"');
    expect(html).not.toMatch(/nonce=[^&]*&quot;&gt;x\(\)/);
  });

  it("waits for the reply to finish, without showing its source", () => {
    const html = reply("streaming");
    expect(html).not.toContain("iframe");
    expect(html).not.toContain("Araras");
  });
});
