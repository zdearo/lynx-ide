import { describe, expect, it } from "vitest";

import { atomicSpans, replyParts } from "@/bots/generated-ui/reply-blocks";
import { nextPacedText, sharedPrefix } from "@/bots/use-streamed-text";

const count = (text: string) =>
  [...new Intl.Segmenter(undefined, { granularity: "grapheme" }).segment(text)]
    .length;

/** Draws `target` one step at a time and returns every visible text, from the first step on. */
function drawAll(target: string): string[] {
  const spans = atomicSpans(target);
  const steps: string[] = [];
  let shown = "";
  while (shown !== target) {
    shown = nextPacedText(shown, target, spans);
    steps.push(shown);
    if (steps.length > target.length + 10) throw new Error("does not end");
  }
  return steps;
}

const UI = [
  "```lynx-ui",
  JSON.stringify({
    title: "Escolha",
    fields: Array(300).fill({ label: "campo" }),
  }),
  "```",
].join("\n");

describe("nextPacedText", () => {
  it("adds exactly one grapheme of prose per step, even when a large burst has arrived", () => {
    const target = "Seletor, gráfico e campos editáveis. ".repeat(40);
    let shown = "";
    while (shown !== target) {
      const next = nextPacedText(shown, target, []);
      expect(count(next)).toBe(count(shown) + 1);
      shown = next;
    }
  });

  it("keeps emoji and combining characters together", () => {
    const target = "👩🏽‍💻é!";
    const first = nextPacedText("", target, []);
    expect(first).toBe("👩🏽‍💻");
    expect(nextPacedText(first, target, [])).toBe("👩🏽‍💻é");
  });

  it("starts again from the shared part when the target no longer continues what is shown", () => {
    expect(nextPacedText("Resposta anterior", "Outra resposta", [])).toBe("");
  });

  it("stops at the end of the target", () => {
    expect(nextPacedText("pronto", "pronto", [])).toBe("pronto");
  });

  it("takes a closed UI block in one step, so its JSON costs no frames", () => {
    const head = "Veja abaixo.\n\n";
    const tail = "\n\nFim.";
    const target = `${head}${UI}${tail}`;
    // One step per prose grapheme before the block, one for the whole block, then the prose after it.
    expect(drawAll(target).length).toBe(count(head) + 1 + count(tail));
  });

  it("parks at an open block: the visible reply hides its JSON until it closes", () => {
    const open = 'Antes.\n\n```lynx-ui\n{"title": "Esc';
    const last = drawAll(open).at(-1);
    expect(last).toBe(open);
    expect(replyParts(last ?? "", "streaming")).toEqual([
      { kind: "markdown", text: "Antes.\n\n" },
      { kind: "building" },
    ]);
  });

  it("goes back to the shared part when the final text is rewritten, then types on", () => {
    expect(
      nextPacedText("Vou montar o divisor", "Vou montar um divisor", []),
    ).toBe("Vou montar ");
    expect(sharedPrefix("👩🏽", "👩🏾 fim")).toBe("");
  });
});
