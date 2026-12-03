import { describe, expect, it } from "vitest";

import { preservesNoteMarkdown } from "@/team/team-note-markdown";

describe("lossless Notes editing", () => {
  it("allows another spelling of the same Markdown structure", () => {
    expect(
      preservesNoteMarkdown(
        "## Scope\n\n- **Login**",
        "## Scope\n\n* __Login__\n",
      ),
    ).toBe(true);
  });

  it.each([
    [
      "| Current | Expected |\n| --- | --- |\n| 1 | 2 |",
      "Current Expected 1 2",
    ],
    ["Done.[^refs]\n\n[^refs]: Look here.", "Done."],
    ["- [x] Keep context", "- Keep context"],
    ['<a id="reference"></a>\n\nNotes', "Notes"],
    [
      "[named link][ref]\n\n[ref]: https://example.com",
      "[named link](https://example.com)",
    ],
  ])("does not allow the editor to silently flatten %s", (source, rendered) => {
    expect(preservesNoteMarkdown(source, rendered)).toBe(false);
    expect(preservesNoteMarkdown(source, source)).toBe(true);
  });

  it("distinguishes code language tags and explicit hard breaks", () => {
    expect(
      preservesNoteMarkdown("```sh\necho hello\n```", "```\necho hello\n```"),
    ).toBe(false);
    expect(preservesNoteMarkdown("a  \nb", "a\nb")).toBe(false);
  });
});
