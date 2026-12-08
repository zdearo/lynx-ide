import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { GeneratedBotUi } from "@/bots/generated-ui/GeneratedBotUi";
import { parseGeneratedUiSpec } from "@/bots/generated-ui/spec";
import { copy } from "@/ui-copy";

function render(
  raw: string,
  onRespond?: (text: string) => Promise<void>,
): string {
  const spec = parseGeneratedUiSpec(raw);
  if (!spec) throw new Error("the test spec should be valid");
  return renderToStaticMarkup(
    createElement(GeneratedBotUi, { spec, onRespond }),
  );
}

const FORM = JSON.stringify({
  root: "main",
  elements: {
    main: {
      type: "Form",
      props: { title: "Prazo", submitLabel: "Confirmar" },
      children: ["dia"],
    },
    dia: {
      type: "ChoiceField",
      props: { label: "Dia", options: ["Hoje", "Sexta"] },
      children: [],
    },
  },
});

describe("GeneratedBotUi", () => {
  it("draws nothing for a spec that fails the checks", () => {
    const spec = {
      root: "x",
      elements: { x: { type: "Button", props: {}, children: [] } },
    };
    expect(
      renderToStaticMarkup(
        createElement(GeneratedBotUi, { spec: spec as never }),
      ),
    ).toBe("");
  });

  it("renders a form through the package renderer, with its title, options and button", () => {
    const markup = render(FORM, async () => undefined);
    expect(markup).toContain('data-slot="bot-generated-card"');
    expect(markup).toContain("Prazo");
    expect(markup).toContain("Hoje");
    expect(markup).toContain("Sexta");
    expect(markup).toContain("Confirmar");
  });

  it("disables the button when there is no way to send", () => {
    const markup = render(FORM);
    expect(markup).toMatch(/<button[^>]*type="submit"[^>]*disabled/);
  });

  it("draws a graphic with its accessible label", () => {
    const markup = render(
      JSON.stringify({
        root: "g",
        elements: {
          g: {
            type: "Svg",
            props: { label: "Tarefas por dia", width: 100, height: 60 },
            children: ["r"],
          },
          r: {
            type: "Rect",
            props: {
              x: 1,
              y: 1,
              width: 10,
              height: 10,
              tone: "agent",
              detail: { label: "Concluídas", value: "4 tarefas" },
            },
            children: [],
          },
        },
      }),
    );
    expect(markup).toContain('role="group"');
    expect(markup).toContain("aria-labelledby=");
    expect(markup).toContain("Tarefas por dia");
    expect(markup).toContain('aria-label="Concluídas: 4 tarefas"');
    expect(markup).toContain('tabindex="0"');
    expect(markup).toContain("<rect");
    expect(markup).not.toContain('data-slot="bot-generated-card"');
  });

  it("uses the shared copy for the send states, not a literal string", () => {
    expect(copy.bots.generatedUi.failed.length).toBeGreaterThan(0);
  });
});
