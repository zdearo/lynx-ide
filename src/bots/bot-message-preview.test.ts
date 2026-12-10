import { describe, expect, it } from "vitest";
import { previewText } from "@/bots/bot-message-preview";
import { copy } from "@/ui-copy";

describe("bot message previews", () => {
  it("keeps the prose around generated UI without showing widget payloads", () => {
    const text = 'First.\n\n```lynx-ui\n{"root":"form"}\n```\n\nContinue.';
    expect(previewText({ author: "bot", text })).toBe("First. Continue.");
    expect(previewText({ author: "user", text })).toContain('"root"');
  });

  it("labels a reply containing only a generated panel", () => {
    expect(previewText({ author: "bot", text: "~~~lynx-ui\n{}\n~~~" })).toBe(
      copy.bots.sidebar.interactiveReply,
    );
  });
});
