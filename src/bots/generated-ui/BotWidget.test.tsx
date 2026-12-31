import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { BotReplyContent } from "@/bots/generated-ui/BotReplyContent";
import {
  froze,
  markAlive,
  markRunning,
} from "@/bots/generated-ui/widget-guard";

const reply = (state: "complete" | "streaming") =>
  renderToStaticMarkup(
    createElement(BotReplyContent, {
      text: "Clima:\n\n```lynx-widget\n<title>Araras</title><script>x()</script><b>30</b>\n```",
      state,
    }),
  );

describe("a lynx-widget block", () => {
  it("is drawn in a frame of its own that reaches no network", () => {
    const html = reply("complete");
    expect(html).toContain('sandbox="allow-scripts"');
    expect(html).not.toContain("allow-same-origin");
    expect(html).toContain("default-src &#x27;none&#x27;");
    expect(html).toContain('title="Araras"');
  });

  it("waits for the reply to finish, without showing its source", () => {
    const html = reply("streaming");
    expect(html).not.toContain("iframe");
    expect(html).not.toContain("Araras");
  });
});

describe("the freeze guard", () => {
  it("holds back a widget left marked by a run that never answered", () => {
    const store = new Map([["lynx.widget.pending", '["old"]']]);
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, value: string) => store.set(key, value),
    });
    expect(froze("old")).toBe(true);
    markRunning("new");
    expect(froze("new")).toBe(false);
    markAlive("old");
    markAlive("new");
    expect(store.get("lynx.widget.pending")).toBe("[]");
    vi.unstubAllGlobals();
  });
});
