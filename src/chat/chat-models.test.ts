import { describe, expect, it } from "vitest";

import { familyOf, resolveChoice } from "./chat-models";

const model = (id: string, efforts: string[]) => ({
  id,
  name: id,
  description: null,
  efforts,
});

describe("chat models", () => {
  it("takes the version off a model's name", () => {
    expect(
      ["Opus 5.6", "GPT-5.5", "DeepSeek V4.1 Flash", "Big Pickle"].map(
        familyOf,
      ),
    ).toEqual(["Opus", "GPT", "DeepSeek", "Big Pickle"]);
  });

  it("always names a model and, when it takes one, an effort", () => {
    const models = [
      model("opus", ["low", "medium", "high"]),
      model("flat", []),
      model("steep", ["high", "max"]),
    ];
    expect(resolveChoice(models, undefined)).toEqual({
      model: "opus",
      effort: "medium",
    });
    expect(resolveChoice(models, { model: "gone", effort: "high" })).toEqual({
      model: "opus",
      effort: "high",
    });
    expect(resolveChoice(models, { model: "flat", effort: "high" })).toEqual({
      model: "flat",
      effort: null,
    });
    expect(resolveChoice(models, { model: "steep", effort: "low" })).toEqual({
      model: "steep",
      effort: "high",
    });
  });
});
