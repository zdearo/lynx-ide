import type { ChatChoice, ModelOption } from "@/bindings";

export type ModelChoice = Pick<ChatChoice, "model" | "effort">;

/** OpenCode names a model `provider/model`; the other agents have no provider. */
export const providerOf = (model: string) =>
  model.slice(0, Math.max(model.indexOf("/"), 0));

/** The model's line, without its version: "Opus 5.6" is an Opus, "GPT-5.5" a GPT. */
export function familyOf(name: string) {
  const version = name.search(/[\s-]*v?\d/i);
  return version > 0 ? name.slice(0, version) : name;
}

export function groupBy(
  models: readonly ModelOption[],
  key: (model: ModelOption) => string,
) {
  const groups = new Map<string, ModelOption[]>();
  for (const model of models)
    groups.set(key(model), [...(groups.get(key(model)) ?? []), model]);
  return [...groups];
}

/**
 * What a message is sent with: what the person wants, as far as the models on offer allow.
 * Nothing is left to an unnamed default, so the screen shows what runs.
 */
export function resolveChoice(
  models: readonly ModelOption[],
  wanted: ModelChoice | undefined,
): ModelChoice {
  const model =
    models.find((entry) => entry.id === wanted?.model) ?? models[0] ?? null;
  const efforts = model?.efforts ?? [];
  const effort = [wanted?.effort, "medium", efforts[0]].find(
    (entry) => entry && efforts.includes(entry),
  );
  return { model: model?.id ?? null, effort: effort ?? null };
}
