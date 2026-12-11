import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { BotReplyContent } from "@/bots/generated-ui/BotReplyContent";
import { copy } from "@/ui-copy";

const SPEC = JSON.stringify({
  root: "t",
  elements: {
    t: { type: "Text", props: { text: "Escolha uma opção" }, children: [] },
  },
});

const render = (
  text: string,
  state: "streaming" | "complete" | "cut",
  wideReplies?: boolean,
) =>
  renderToStaticMarkup(
    createElement(BotReplyContent, { text, state, wideReplies }),
  );

describe("BotReplyContent", () => {
  it("draws a finished reply's UI and keeps its text", () => {
    const markup = render(
      `Veja abaixo.\n\n\`\`\`lynx-ui\n${SPEC}\n\`\`\``,
      "complete",
    );

    expect(markup).toContain("Veja abaixo.");
    expect(markup).toContain("Escolha uma opção");
    expect(markup).not.toContain("lynx-ui");
    expect(markup).not.toContain('"root"');
  });

  it("hides the JSON while streaming and keeps the Markdown before it", () => {
    const markup = render(
      `Vou montar.\n\n\`\`\`lynx-ui\n{"root":"t","elem`,
      "streaming",
    );

    expect(markup).toContain("Vou montar.");
    expect(markup).not.toContain("root");
    expect(markup).not.toContain(copy.bots.chat.uiCut);
  });

  it("shows an expandable thinking summary but not closed UI during streaming", () => {
    const markup = render(
      `\`\`\`lynx-progress\nChecking totals.\n\`\`\`\n\n\`\`\`lynx-ui\n${SPEC}\n\`\`\`\n\nNext…`,
      "streaming",
    );
    expect(markup).toContain('aria-expanded="false"');
    expect(markup).toContain(copy.bots.chat.thinkingSummary);
    expect(markup).not.toContain("Escolha uma opção");
    expect(markup).toContain("Next…");
  });

  it("reveals a usable form without showing an earlier disabled version", () => {
    const form = JSON.stringify({
      root: "form",
      elements: {
        form: {
          type: "Form",
          props: { title: "Prazo", submitLabel: "Confirmar" },
          children: ["day"],
        },
        day: {
          type: "ChoiceField",
          props: { label: "Dia", options: ["Hoje", "Sexta"] },
          children: [],
        },
      },
    });
    const text = `Qual dia funciona?\n\n\`\`\`lynx-ui\n${form}\n\`\`\`\n\nConfirme o dia a seguir.`;
    const atState = (state: "streaming" | "complete") =>
      renderToStaticMarkup(
        createElement(BotReplyContent, {
          text,
          state,
          onRespond: async () => undefined,
        }),
      );

    expect(atState("streaming")).not.toContain("<form");
    const completed = atState("complete");
    expect(completed).toMatch(/<button[^>]*type="submit"/);
    expect(completed.indexOf("Confirme o dia a seguir.")).toBeLessThan(
      completed.indexOf("<form"),
    );
    expect(atState("complete")).not.toMatch(/<button[^>]*\sdisabled(?:[=>\s])/);
  });

  it("shows a readable notice, not the JSON, for a block that never closed", () => {
    const markup = render(`\`\`\`lynx-ui\n{"root":"t","elem`, "complete");

    expect(markup).toContain(copy.bots.chat.uiCut);
    expect(markup).not.toContain("root");
  });

  it("shows a readable notice for a finished block that is not a valid spec", () => {
    const markup = render(
      `\`\`\`lynx-ui\n{"root":"missing","elements":{}}\n\`\`\``,
      "complete",
    );

    expect(markup).toContain(copy.bots.chat.uiInvalid);
    expect(markup).not.toContain("elements");
  });

  it("shows the notice for a cut reply even when its block is closed", () => {
    const markup = render(`\`\`\`lynx-ui\n${SPEC}\n\`\`\``, "cut");

    expect(markup).toContain(copy.bots.chat.uiCut);
    expect(markup).not.toContain("Escolha uma opção");
  });

  it("keeps the prose measure on Markdown segments by default", () => {
    const markup = render("Veja abaixo.\n\nMais texto.", "complete");

    expect(markup).toContain("max-w-prose");
  });

  it("lets Markdown segments use the full column when wide replies are on", () => {
    const markup = render(
      `Veja abaixo.\n\n\`\`\`lynx-ui\n${SPEC}\n\`\`\``,
      "streaming",
      true,
    );

    expect(markup).not.toContain("max-w-prose");
    expect(markup).toContain("min-w-0");
    expect(markup).not.toContain("Escolha uma opção");
  });
});
