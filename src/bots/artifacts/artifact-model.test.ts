import { describe, expect, it } from "vitest";

import {
  ArtifactActionError,
  type ArtifactErrorKind,
  type ArtifactState,
  canAskDraft,
  commentsOn,
  draftDiff,
  errorKindOf,
} from "@/bots/artifacts/artifact-model";
import { copy } from "@/ui-copy";

const base: ArtifactState = {
  name: "guia",
  head: 2,
  versions: [
    { version: 1, text: "um\ndois" },
    { version: 2, text: "um\ndois\ntrês" },
  ],
  comments: [
    { id: "c1", version: 1, text: "velho", at: 1 },
    { id: "c2", version: 2, text: "novo", at: 2 },
  ],
  draft: null,
};

describe("canAskDraft", () => {
  it("asks only with a version, no draft waiting, the bot free and not confidential", () => {
    expect(canAskDraft(base, { busy: false, confidential: false })).toBe(true);
    expect(
      canAskDraft(
        { ...base, head: null },
        { busy: false, confidential: false },
      ),
    ).toBe(false);
    expect(
      canAskDraft(
        {
          ...base,
          draft: { id: "d", basedOn: 2, text: "x", at: 1, comments: [] },
        },
        { busy: false, confidential: false },
      ),
    ).toBe(false);
    expect(canAskDraft(base, { busy: true, confidential: false })).toBe(false);
    expect(canAskDraft(base, { busy: false, confidential: true })).toBe(false);
  });
});

describe("commentsOn", () => {
  it("returns only the comments of that version", () => {
    expect(commentsOn(base, 1).map((comment) => comment.id)).toEqual(["c1"]);
    expect(commentsOn(base, 3)).toEqual([]);
  });
});

describe("draftDiff", () => {
  it("compares the draft with the latest version, and is null without a draft", () => {
    expect(draftDiff(base)).toBeNull();

    const diff = draftDiff({
      ...base,
      draft: { id: "d", basedOn: 2, text: "um\ntrês", at: 1, comments: [] },
    });

    expect(diff).toEqual([
      { kind: "same", text: "um" },
      { kind: "removed", text: "dois" },
      { kind: "same", text: "três" },
    ]);
  });
});

describe("errorKindOf", () => {
  it("keeps the kind of an action error and calls anything else other", () => {
    expect(errorKindOf(new ArtifactActionError("conflict"))).toBe("conflict");
    expect(errorKindOf(new Error("rede"))).toBe("other");
    expect(errorKindOf("texto")).toBe("other");
  });

  it("has a line of copy for every kind the screen can show", () => {
    const kinds: ArtifactErrorKind[] = [
      "conflict",
      "draftChanged",
      "draftExists",
      "engine",
      "emptyRevision",
      "confidential",
      "busy",
      "other",
    ];
    for (const kind of kinds) {
      expect(copy.bots.artifacts.errors[kind].length, kind).toBeGreaterThan(0);
    }
  });
});
