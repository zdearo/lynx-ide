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
      // Count only what was added: recounting the whole text each step timed out under load.
      expect(count(next.slice(shown.length))).toBe(1);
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

  it("reveals a larger budget in one step, cut at a grapheme boundary", () => {
    const target = "👩🏽‍💻abc";
    const next = nextPacedText("", target, [], 2);
    // The emoji is one grapheme but larger than the budget; it still goes whole, never split.
    expect(next).toBe("👩🏽‍💻");
    expect(nextPacedText(next, target, [], 2)).toBe("👩🏽‍💻ab");
  });

  it("takes a whole UI block at once whatever the budget", () => {
    const head = "Veja.\n\n";
    const target = `${head}${UI}\n\nFim.`;
    const spans = atomicSpans(target);
    expect(nextPacedText(head, target, spans, 1)).toBe(`${head}${UI}`);
  });

  it("uses one budget across multiple prose regions without cutting a block or a grapheme", () => {
    const head = "é.\n\n";
    const between = "\n\n👩🏽‍💻 texto.\n\n";
    const tail = "\n\nFim.";
    const target = `${head}${UI}${between}${UI}${tail}`;
    const spans = atomicSpans(target);
    const throughFirst = `${head}${UI}`;
    expect(nextPacedText("", target, spans, head.length)).toBe(head);
    expect(nextPacedText("", target, spans, head.length + 1)).toBe(
      throughFirst,
    );
    expect(nextPacedText(throughFirst, target, spans, 3)).toBe(
      `${throughFirst}\n\n👩🏽‍💻`,
    );
    expect(
      nextPacedText(
        throughFirst,
        target,
        spans,
        between.length + UI.length + 1,
      ),
    ).toBe(`${throughFirst}${between}${UI}\n`);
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
    ]);
  });

  it("goes back to the shared part when the final text is rewritten, then types on", () => {
    expect(
      nextPacedText("Vou montar o divisor", "Vou montar um divisor", []),
    ).toBe("Vou montar ");
    expect(sharedPrefix("👩🏽", "👩🏾 fim")).toBe("");
  });
});
