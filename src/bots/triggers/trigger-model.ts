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
  };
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

export function threadFromRun(botId: string, conversation: string | null) {
  const prefix = `bot:${botId}:`;
  if (!conversation?.startsWith(prefix)) return null;
  const thread = conversation.slice(prefix.length);
  return thread && !thread.includes(":") ? thread : null;
}
