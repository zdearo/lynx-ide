import { describe, expect, it } from "vitest";

import { atomicSpans, replyParts } from "@/bots/generated-ui/reply-blocks";

const SPEC =
  '{"root":"a","elements":{"a":{"type":"Text","props":{},"children":[]}}}';

describe("replyParts", () => {
  it("keeps a reply without blocks as one Markdown part", () => {
    expect(replyParts("Olá, **mundo**.", "complete")).toEqual([
      { kind: "markdown", text: "Olá, **mundo**." },
    ]);
  });

  it("keeps ordinary fences, mentions and incomplete info strings as Markdown", () => {
    const text =
      "Uma menção a lynx-ui.\n\n```ts\nconst text = 'lynx-ui';\n```\n\n```lynx-u";
    expect(replyParts(text, "streaming")).toEqual([{ kind: "markdown", text }]);
    expect(atomicSpans(text)).toEqual([]);
  });

  it("lets Markdown interpret escaped and encoded fence info strings", () => {
    for (const info of ["lynx\\-ui", "lynx&#45;ui", "l&#121;nx-ui"]) {
      const text = `  ~~~${info}\n  ${SPEC}\n  ~~~`;
      expect(
        replyParts(text, "complete").find((part) => part.kind === "ui"),
      ).toEqual({ kind: "ui", raw: SPEC });
      expect(atomicSpans(text)).toHaveLength(1);
    }
  });

  it("splits a closed root lynx-ui fence out, keeping the text around it in order", () => {
    const text = `Antes\n\n\`\`\`lynx-ui\n${SPEC}\n\`\`\`\n\nDepois`;
    expect(replyParts(text, "complete")).toEqual([
      { kind: "markdown", text: "Antes\n\n" },
      { kind: "ui", raw: SPEC },
      { kind: "markdown", text: "\n\nDepois" },
    ]);
  });

  it("accepts a tilde fence and an empty closed block", () => {
    expect(replyParts("~~~lynx-ui\n{}\n~~~", "complete")).toEqual([
      { kind: "ui", raw: "{}" },
    ]);
    expect(replyParts("```lynx-ui\n```", "complete")).toEqual([
      { kind: "ui", raw: "" },
    ]);
  });

  it("ignores fences whose info is not exactly lynx-ui", () => {
    for (const info of ["json", "lynx-ui extra", "lynx-uix"]) {
      const text = `\`\`\`${info}\n${SPEC}\n\`\`\``;
      expect(replyParts(text, "complete")).toEqual([
        { kind: "markdown", text },
      ]);
    }
  });

  it("ignores a lynx-ui fence nested in a list or a quote", () => {
    const text = `- item\n\n  \`\`\`lynx-ui\n  ${SPEC}\n  \`\`\``;
    expect(replyParts(text, "complete").map((part) => part.kind)).toEqual([
      "markdown",
    ]);
    expect(
      replyParts(`> \`\`\`lynx-ui\n> ${SPEC}\n> \`\`\``, "complete").map(
        (part) => part.kind,
      ),
    ).toEqual(["markdown"]);
  });

  it("hides incomplete UI without a placeholder and keeps the Markdown before it", () => {
    const text = `Vou montar.\n\n\`\`\`lynx-ui\n{"root":"a","elem`;
    expect(replyParts(text, "streaming")).toEqual([
      { kind: "markdown", text: "Vou montar.\n\n" },
    ]);
  });

  it("does not reveal a closed UI block while the remaining reply streams", () => {
    const text = `\`\`\`lynx-ui\n${SPEC}\n\`\`\`\nFim`;
    expect(replyParts(text, "streaming")).toEqual([
      { kind: "markdown", text: "\nFim" },
    ]);
    expect(replyParts(text, "complete")).toEqual([
      { kind: "ui", raw: SPEC },
      { kind: "markdown", text: "\nFim" },
    ]);
  });

  it("keeps an in-progress thinking summary separate from the answer", () => {
    expect(
      replyParts("```lynx-progress\nChecking the totals\n``", "streaming"),
    ).toEqual([{ kind: "progress", text: "Checking the totals" }]);
    expect(
      replyParts(
        "```lynx-progress\nTotals verified.\n```\n\nAnswer",
        "complete",
      ),
    ).toEqual([
      { kind: "progress", text: "Totals verified." },
      { kind: "markdown", text: "\n\nAnswer" },
    ]);
  });

  it("marks an unclosed block of a complete reply as cut, not as JSON", () => {
    const text = `Veja:\n\n\`\`\`lynx-ui\n{"root":"a","elem`;
    expect(replyParts(text, "complete")).toEqual([
      { kind: "markdown", text: "Veja:\n\n" },
      { kind: "cut" },
    ]);
  });

  it("marks a closed block of a cut reply as cut", () => {
    const text = `\`\`\`lynx-ui\n${SPEC}\n\`\`\``;
    expect(replyParts(text, "cut")).toEqual([{ kind: "cut" }]);
  });

  it("closes a fence only with its own character and at least its own length", () => {
    // A longer opening is closed by a shorter run of the same character only at the end of the reply.
    expect(replyParts("````lynx-ui\n{}\n```", "complete")).toEqual([
      { kind: "cut" },
    ]);
    // Tildes opened, backticks closing: not a close, so it runs to the end.
    expect(replyParts("~~~lynx-ui\n{}\n```", "complete")).toEqual([
      { kind: "cut" },
    ]);
    // Backticks opened, tildes closing: also not a close.
    expect(replyParts("```lynx-ui\n{}\n~~~", "complete")).toEqual([
      { kind: "cut" },
    ]);
    // A closer of the same character and length, or longer, does close it.
    expect(replyParts("````lynx-ui\n{}\n````", "complete")).toEqual([
      { kind: "ui", raw: "{}" },
    ]);
    expect(replyParts("```lynx-ui\n{}\n`````", "complete")).toEqual([
      { kind: "ui", raw: "{}" },
    ]);
  });

  it("keeps the offsets right after characters outside the BMP", () => {
    const text = `Oi 🦊 e \`\`\`\n\n\`\`\`lynx-ui\n${SPEC}\n\`\`\``;
    expect(replyParts(text, "complete")).toEqual([
      { kind: "markdown", text: "Oi 🦊 e ```\n\n" },
      { kind: "ui", raw: SPEC },
    ]);
  });

  it("keeps every block in a reply that has two", () => {
    const text = `\`\`\`lynx-ui\n{"a":1}\n\`\`\`\n\n\`\`\`lynx-ui\n{"b":2}\n\`\`\``;
    expect(
      replyParts(text, "complete").filter((part) => part.kind === "ui"),
    ).toEqual([
      { kind: "ui", raw: '{"a":1}' },
      { kind: "ui", raw: '{"b":2}' },
    ]);
  });
});
