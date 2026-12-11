import type {
  BotTriggerView,
  TriggerConfig,
  TriggerEventKind,
  TriggerRequest,
  TriggerSource,
} from "@/bindings";

import { botTriggers } from "@/ui-copy/bot-triggers";

export const PR_EVENTS = [
  "github.pull_request.opened",
  "github.pull_request.reopened",
  "github.pull_request.synchronize",
  "github.pull_request.ready_for_review",
] as const;

export const GITHUB_EVENTS = [
  ...PR_EVENTS,
  "github.workflow_run.failed",
] as const;
export const WEBHOOK_EVENTS = ["webhook.received"] as const;
export const TRIGGER_PROVIDERS = ["githubEvents", "generic"] as const;
export type TriggerProvider = (typeof TRIGGER_PROVIDERS)[number];

export type TriggerApi = (
  botId: string,
  request: TriggerRequest,
) => Promise<BotTriggerView>;

export function blankTrigger(): TriggerConfig {
  return {
    name: "",
    sourceId: "",
    events: [],
    targetBranch: null,
    label: null,
    ignoreDrafts: false,
    allowPublish: false,
    checkProfile: null,
    webhookPayload: null,
    instructions: "",
    skill: null,
  };
}

export function eventOptions(
  source?: TriggerSource,
): readonly TriggerEventKind[] {
  switch (source?.kind) {
    case "githubEvents":
      return GITHUB_EVENTS;
    case "generic":
      return WEBHOOK_EVENTS;
    default:
      return [];
  }
}

export function allowsBranch(events: readonly TriggerEventKind[]) {
  return (
    events.length > 0 && events.every((event) => event !== "webhook.received")
  );
}

export function allowsPrFilters(events: readonly TriggerEventKind[]) {
  return (
    events.length > 0 &&
    events.every((event) => PR_EVENTS.some((pr) => pr === event))
  );
}

export function selectSource(
  config: TriggerConfig,
  source: TriggerSource | undefined,
): TriggerConfig {
  const options = eventOptions(source);
  return {
    ...config,
    sourceId: source?.id ?? "",
    events: options.length === 1 ? [...options] : [],
    targetBranch: null,
    label: null,
    ignoreDrafts: false,
    allowPublish: false,
    checkProfile: null,
    webhookPayload: null,
  };
}

export function sourcesForProvider(
  sources: readonly TriggerSource[],
  provider: TriggerProvider | undefined,
) {
  return sources.filter((row) => row.kind === provider);
}

export function initialTriggerProvider(
  config: TriggerConfig | undefined,
  sources: readonly TriggerSource[],
): TriggerProvider | undefined {
  if (config) {
    const source = sources.find((row) => row.id === config.sourceId);
    const exact = TRIGGER_PROVIDERS.find((kind) => kind === source?.kind);
    if (exact) return exact;
    // Keep a disconnected rule on its original connection type.
    if (config.events.length) {
      return config.events.includes("webhook.received")
        ? "generic"
        : "githubEvents";
    }
  }
  const available = TRIGGER_PROVIDERS.filter((kind) =>
    sources.some((row) => row.kind === kind),
  );
  return available.length === 1 ? available[0] : undefined;
}

export function selectTriggerProvider(
  config: TriggerConfig,
  sources: readonly TriggerSource[],
  provider: TriggerProvider,
): TriggerConfig {
  const matching = sourcesForProvider(sources, provider);
  if (matching.some((row) => row.id === config.sourceId)) return config;
  return selectSource(config, matching.length === 1 ? matching[0] : undefined);
}

export function normalizeTrigger(config: TriggerConfig): TriggerConfig {
  const optional = (value: string | null) => value?.trim() || null;
  const prFilters = allowsPrFilters(config.events);
  return {
    ...config,
    name: config.name.trim(),
    instructions: config.instructions.trim(),
    events: [...new Set(config.events)],
    targetBranch: allowsBranch(config.events)
      ? optional(config.targetBranch)
      : null,
    label: prFilters ? optional(config.label) : null,
    ignoreDrafts: prFilters && config.ignoreDrafts,
    allowPublish: prFilters && config.allowPublish === true,
    checkProfile: prFilters ? optional(config.checkProfile ?? null) : null,
    webhookPayload: config.events.includes("webhook.received")
      ? (config.webhookPayload ?? null)
      : null,
    skill: config.skill || null,
  };
}

export function triggerTooLong(config: TriggerConfig) {
  const size = (value: string | null) =>
    new TextEncoder().encode(value ?? "").length;
  return (
    size(config.name) > 64 ||
    size(config.targetBranch) > 200 ||
    size(config.label) > 120 ||
    size(config.checkProfile ?? null) > 64 ||
    size(config.instructions) > 8192
  );
}

export function sourceName(source?: TriggerSource) {
  if (!source) return botTriggers.sourceUnavailable;
  return source.active
    ? source.label
    : `${source.label} · ${botTriggers.sourcePaused}`;
}

export function sourceChoiceName(
  source: TriggerSource,
  choices: readonly TriggerSource[],
) {
  const duplicates = choices.filter(
    (row) => row.label === source.label && row.id !== source.id,
  );
  if (duplicates.length === 0) return sourceName(source);

  const suffix = source.id.slice(-8);
  const id = duplicates.some((row) => row.id.endsWith(suffix))
    ? source.id
    : `…${suffix}`;
  return sourceName({ ...source, label: `${source.label} · ${id}` });
}

export function threadFromRun(botId: string, conversation: string | null) {
  const prefix = `bot:${botId}:`;
  if (!conversation?.startsWith(prefix)) return null;
  const thread = conversation.slice(prefix.length);
  return thread && !thread.includes(":") ? thread : null;
}
