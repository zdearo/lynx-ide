import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type {
  ArtifactActions,
  ArtifactState,
} from "@/bots/artifacts/artifact-model";
import { ArtifactReview } from "@/bots/artifacts/ArtifactReview";
import { copy } from "@/ui-copy";

const actions: ArtifactActions = {
  addComment: async () => undefined,
  askDraft: async () => undefined,
  acceptDraft: async () => undefined,
  discardDraft: async () => undefined,
};

const state: ArtifactState = {
  name: "guia",
  head: 1,
  versions: [{ version: 1, text: "um\ndois" }],
  comments: [{ id: "c1", version: 1, text: "encurta isto", at: 1 }],
  draft: null,
};

const render = (overrides: Partial<ArtifactState>, confidential = false) =>
  renderToStaticMarkup(
    createElement(ArtifactReview, {
      state: { ...state, ...overrides },
      actions,
      confidential,
    }),
  );

describe("ArtifactReview", () => {
  it("lists the versions, the text of the latest one and its comments", () => {
    const markup = render({});

    expect(markup).toContain(copy.bots.artifacts.version(1));
    expect(markup).toContain("dois");
    expect(markup).toContain("encurta isto");
    expect(markup).toContain(copy.bots.artifacts.askDraft);
  });

  it("asks for a revision only when one can be asked, and says so when the bot is confidential", () => {
    expect(render({}, true)).not.toContain(copy.bots.artifacts.askDraft);
    expect(render({}, true)).toContain(copy.bots.artifacts.confidential);
  });

  it("shows a waiting draft as a diff with the change named in words, and offers accept and discard", () => {
    const markup = render({
      draft: { id: "d", basedOn: 1, text: "um\ntrês", at: 1, comments: [] },
    });

    expect(markup).toContain(copy.bots.artifacts.basedOn(1));
    expect(markup).toContain(`${copy.bots.artifacts.removed}: `);
    expect(markup).toContain(`${copy.bots.artifacts.added}: `);
    expect(markup).toContain(copy.bots.artifacts.accept);
    expect(markup).toContain(copy.bots.artifacts.discard);
    expect(markup).not.toContain(copy.bots.artifacts.askDraft);
  });

  it("says a draft with the same text changes nothing", () => {
    const markup = render({
      draft: { id: "d", basedOn: 1, text: "um\ndois", at: 1, comments: [] },
    });

    expect(markup).toContain(copy.bots.artifacts.noChanges);
  });

  it("explains that there is no version before anything can be revised", () => {
    const markup = render({ head: null, versions: [] });

    expect(markup).toContain(copy.bots.artifacts.noVersion);
    expect(markup).toMatch(
      new RegExp(`disabled=""[^>]*>${copy.bots.artifacts.askDraft}`),
    );
  });
});
