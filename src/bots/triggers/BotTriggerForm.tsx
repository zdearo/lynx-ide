import { isHostBot } from "@/bots/bots-store";
import { useEffect, useId, useState } from "react";
import { CheckSquareIcon, SquareIcon } from "@phosphor-icons/react";

import {
  commands,
  type ManagedBotSkill,
  type TriggerConfig,
  type TriggerEventKind,
  type TriggerSource,
  type TriggerView,
} from "@/bindings";
import {
  allowsBranch,
  allowsPrFilters,
  blankTrigger,
  eventOptions,
  initialTriggerProvider,
  normalizeTrigger,
  selectSource,
  selectTriggerProvider,
  sourceChoiceName,
  sourcesForProvider,
  TRIGGER_PROVIDERS,
  triggerTooLong,
} from "@/bots/triggers/trigger-model";
import { Button } from "@/components/ui/button";
import { TriggerDisclosure } from "@/bots/triggers/TriggerDisclosure";
import { TriggerInstructions } from "@/bots/triggers/TriggerInstructions";
import { WebhookPayloadSettings } from "@/bots/triggers/WebhookPayloadSettings";
import { validWebhookPayload } from "@/bots/triggers/webhook-payload-model";
import {
  editableTriggerInstructions,
  triggerSkillLinks,
} from "@/bots/triggers/trigger-skill-links";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { cn } from "@/lib/utils";
import { Input } from "@/components/ui/input";
import { unwrap } from "@/lib/ipc-result";
import { botTriggers as text } from "@/ui-copy/bot-triggers";

const hint = "text-meta leading-relaxed text-muted-foreground";
const labelClass = "grid min-w-0 gap-1.5 text-nested font-medium";
const selectClass = "w-full min-w-0 bg-background text-ui";

export function BotTriggerForm({
  botId,
  initial,
  sources,
  commentRepositories = [],
  busy,
  problem,
  onCancel,
  onSave,
}: {
  botId: string;
  initial?: TriggerView;
  sources: TriggerSource[];
  commentRepositories?: readonly string[];
  busy: boolean;
  problem: string;
  onCancel: () => void;
  onSave: (config: TriggerConfig) => void;
}) {
  const field = useId();
  const [config, setConfig] = useState<TriggerConfig>(() => {
    if (initial) return initial.config;
    return selectSource(
      blankTrigger(),
      sources.length === 1 ? sources[0] : undefined,
    );
  });
  const [skills, setSkills] = useState<ManagedBotSkill[] | null>(null);
  const [skillError, setSkillError] = useState(false);
  const [instructions, setInstructions] = useState(() =>
    editableTriggerInstructions(initial?.config),
  );
  useEffect(() => {
    let active = true;
    // A host's bot has no skills there.
    void (
      isHostBot(botId)
        ? Promise.resolve([])
        : unwrap(commands.botsSkillsInventory(botId))
    ).then(
      (rows: ManagedBotSkill[]) => {
        if (active) setSkills(rows.filter((row) => row.enabled));
      },
      () => {
        if (active) setSkillError(true);
      },
    );
    return () => {
      active = false;
    };
  }, [botId]);

  const [provider, setProvider] = useState(() =>
    initialTriggerProvider(initial?.config, sources),
  );
  const providerSources = sourcesForProvider(sources, provider);
  const source = providerSources.find((row) => row.id === config.sourceId);
  const disconnected = !!config.sourceId && !source;
  const soleSource = providerSources.length === 1 ? providerSources[0] : null;
  const duplicateLabels =
    new Set(providerSources.map((row) => row.label)).size !==
    providerSources.length;
  const choices = eventOptions(source);
  const branchFilters = allowsBranch(config.events);
  const prFilters = allowsPrFilters(config.events);
  const canComment =
    source?.kind === "githubEvents" &&
    commentRepositories.some(
      (name) => source.label.toLowerCase() === name.toLowerCase(),
    );
  const references = triggerSkillLinks(instructions);
  const missingSkill = references.names.find(
    (name) => !skills?.some((skill) => skill.name === name),
  );
  const skillProblem = references.invalid
    ? text.invalidSkillLink
    : references.names.length > 4
      ? text.tooManySkillLinks
      : missingSkill !== undefined
        ? skillError
          ? text.skillError
          : skills
            ? text.unavailableSkillLink(missingSkill)
            : text.loadingSkills
        : "";
  const outgoing = normalizeTrigger({ ...config, instructions, skill: null });
  const tooLong = triggerTooLong(outgoing);
  const valid =
    !!outgoing.name &&
    !!outgoing.instructions &&
    !tooLong &&
    !!source &&
    config.events.length > 0 &&
    config.events.every((event) => choices.includes(event)) &&
    validWebhookPayload(outgoing.webhookPayload) &&
    !skillProblem;
  const set = <K extends keyof TriggerConfig>(
    key: K,
    value: TriggerConfig[K],
  ) => setConfig((old) => ({ ...old, [key]: value }));

  function setEvent(event: TriggerEventKind, active: boolean) {
    setConfig((old) => {
      const events = active
        ? choices.filter(
            (choice) => choice === event || old.events.includes(choice),
          )
        : old.events.filter((chosen) => chosen !== event);
      // Keeping draft text while switching event types would silently re-apply
      // filters the owner could no longer see. Clear only unsupported fields.
      return {
        ...old,
        events,
        targetBranch: allowsBranch(events) ? old.targetBranch : null,
        label: allowsPrFilters(events) ? old.label : null,
        ignoreDrafts: allowsPrFilters(events) && old.ignoreDrafts,
        allowPublish: allowsPrFilters(events) && old.allowPublish === true,
        checkProfile: allowsPrFilters(events) ? old.checkProfile : null,
      };
    });
  }

  const filterSummary = [
    config.targetBranch,
    prFilters ? config.label : null,
    prFilters && config.ignoreDrafts ? text.draftsExcluded : null,
  ]
    .filter(Boolean)
    .join(" · ");
  const capabilityCount =
    Number(canComment || config.allowPublish === true) +
    Number(!!config.checkProfile);

  return (
    <form
      className="flex min-h-0 flex-1 flex-col"
      data-bot-trigger-form
      onSubmit={(event) => {
        event.preventDefault();
        if (valid && !busy) onSave(outgoing);
      }}
    >
      <div
        className="min-h-0 flex-1 overflow-y-auto px-4 py-4"
        data-bot-trigger-scroll
      >
        <fieldset disabled={busy} className="grid min-w-0 gap-4">
          <div className="grid min-w-0 gap-3 sm:grid-cols-2">
            <label className={labelClass}>
              {text.name}
              <Input
                value={config.name}
                placeholder={text.namePlaceholder}
                required
                onChange={(event) => set("name", event.currentTarget.value)}
              />
            </label>
            <div className={labelClass}>
              <label id={`${field}-connection`}>{text.connection}</label>
              <Select
                value={provider ?? ""}
                disabled={busy}
                onValueChange={(value) => {
                  const next = TRIGGER_PROVIDERS.find((kind) => kind === value);
                  if (!next) return;
                  setProvider(next);
                  setConfig((old) => selectTriggerProvider(old, sources, next));
                }}
              >
                <SelectTrigger
                  className={selectClass}
                  aria-labelledby={`${field}-connection`}
                >
                  <SelectValue placeholder={text.chooseConnection} />
                </SelectTrigger>
                <SelectContent position="popper" align="start">
                  {TRIGGER_PROVIDERS.map((kind) => (
                    <SelectItem value={kind} key={kind}>
                      {text.connectionKinds[kind]}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </div>
          {provider && (
            <div className="grid min-w-0 gap-1.5">
              {disconnected && (
                <p className={hint}>{text.disconnectedSource}</p>
              )}
              {providerSources.length > 1 ? (
                <div className={labelClass}>
                  <label id={`${field}-source`}>{text.source}</label>
                  <Select
                    value={source?.id ?? ""}
                    disabled={busy}
                    onValueChange={(id) => {
                      const next = providerSources.find((row) => row.id === id);
                      if (next) setConfig((old) => selectSource(old, next));
                    }}
                  >
                    <SelectTrigger
                      className={selectClass}
                      aria-labelledby={`${field}-source`}
                      aria-describedby={
                        duplicateLabels ? `${field}-source-id` : undefined
                      }
                    >
                      <SelectValue placeholder={text.chooseSource} />
                    </SelectTrigger>
                    <SelectContent position="popper" align="start">
                      {providerSources.map((row) => (
                        <SelectItem value={row.id} key={row.id}>
                          {sourceChoiceName(row, providerSources)}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                  {duplicateLabels && (
                    <p className={hint} id={`${field}-source-id`}>
                      {text.sourceIdHint}
                    </p>
                  )}
                </div>
              ) : source ? (
                <p className={cn(hint, "break-all")}>
                  {text.usingSource(source.label)}
                </p>
              ) : soleSource ? (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="h-auto min-h-8 max-w-full justify-self-start text-left break-all whitespace-normal"
                  onClick={() =>
                    setConfig((old) => selectSource(old, soleSource))
                  }
                >
                  {text.replaceSource(soleSource.label)}
                </Button>
              ) : (
                <p className={hint}>{text.connectSource[provider]}</p>
              )}
              {source && !source.active && (
                <p className={hint}>{text.selectedSourcePaused}</p>
              )}
            </div>
          )}
          {choices.length > 0 && (
            <section
              aria-labelledby={`${field}-events`}
              className="grid min-w-0 gap-2"
            >
              <div className="flex items-baseline justify-between gap-2">
                <h3 id={`${field}-events`} className="text-nested font-medium">
                  {text.events}
                </h3>
                <span className={hint}>
                  {config.events.length
                    ? text.chosenEvents(config.events.length)
                    : text.eventsHint}
                </span>
              </div>
              <div className="grid min-w-0 gap-1.5 sm:grid-cols-2">
                {choices.map((event) => {
                  const selected = config.events.includes(event);
                  const Icon = selected ? CheckSquareIcon : SquareIcon;
                  return (
                    <Button
                      key={event}
                      type="button"
                      size="sm"
                      variant={selected ? "secondary" : "outline"}
                      className={cn(
                        "h-auto min-h-8 w-full justify-start gap-2 px-2.5 py-1.5 text-left text-nested whitespace-normal",
                        selected && "ring-1 ring-inset ring-border",
                      )}
                      aria-pressed={selected}
                      disabled={busy}
                      onClick={() => setEvent(event, !selected)}
                    >
                      <Icon
                        aria-hidden="true"
                        weight={selected ? "fill" : "regular"}
                        className="size-4 shrink-0 text-muted-foreground"
                      />
                      {text.labels[event]}
                    </Button>
                  );
                })}
              </div>
            </section>
          )}
          {source?.kind === "generic" && (
            <WebhookPayloadSettings
              key={source.id}
              value={config.webhookPayload}
              onChange={(payload) => set("webhookPayload", payload)}
            />
          )}
          <section
            aria-labelledby={`${field}-behavior`}
            className="grid min-w-0 gap-2.5 border-t border-border pt-3"
          >
            <h3 id={`${field}-behavior`} className="text-nested font-medium">
              {text.behavior}
            </h3>
            <TriggerInstructions
              value={instructions}
              onChange={setInstructions}
              skills={skills}
              skillError={skillError}
              problem={skillProblem}
            />
          </section>
          {branchFilters && (
            <div className="min-w-0 divide-y divide-border rounded-md bg-muted/40">
              <TriggerDisclosure
                title={text.filters}
                summary={filterSummary || text.noFilters}
              >
                <div
                  className={cn(
                    "grid min-w-0 gap-2.5",
                    prFilters && "sm:grid-cols-2",
                  )}
                >
                  <label className={labelClass}>
                    {text.targetBranch}
                    <Input
                      value={config.targetBranch ?? ""}
                      placeholder={text.targetBranchPlaceholder}
                      onChange={(event) =>
                        set("targetBranch", event.currentTarget.value)
                      }
                    />
                  </label>
                  {prFilters && (
                    <label className={labelClass}>
                      {text.label}
                      <Input
                        value={config.label ?? ""}
                        placeholder={text.labelPlaceholder}
                        onChange={(event) =>
                          set("label", event.currentTarget.value)
                        }
                      />
                    </label>
                  )}
                  <p className={cn(hint, prFilters && "sm:col-span-2")}>
                    {text.targetBranchHint}
                  </p>
                  {prFilters && (
                    <div className="flex min-w-0 items-center justify-between gap-2 sm:col-span-2">
                      <label
                        htmlFor={`${field}-drafts`}
                        className="text-nested"
                      >
                        {text.ignoreDrafts}
                      </label>
                      <Switch
                        id={`${field}-drafts`}
                        size="sm"
                        disabled={busy}
                        checked={config.ignoreDrafts}
                        onCheckedChange={(value) => set("ignoreDrafts", value)}
                      />
                    </div>
                  )}
                </div>
              </TriggerDisclosure>
              {prFilters && !isHostBot(botId) && (
                <TriggerDisclosure
                  title={text.prCapabilities}
                  summary={
                    capabilityCount
                      ? text.capabilitiesApplied(capabilityCount)
                      : text.readOnly
                  }
                >
                  <div className="grid min-w-0 gap-3">
                    {canComment ? (
                      <p className={hint}>{text.officialGitHubComments}</p>
                    ) : (
                      <div className="grid gap-1">
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <label
                            htmlFor={`${field}-publish`}
                            className="text-nested"
                          >
                            {text.allowPublish}
                          </label>
                          <Switch
                            id={`${field}-publish`}
                            size="sm"
                            disabled={busy}
                            checked={config.allowPublish === true}
                            onCheckedChange={(value) =>
                              set("allowPublish", value)
                            }
                          />
                        </div>
                        <p className={hint}>{text.publishHint}</p>
                      </div>
                    )}
                    <label className={labelClass}>
                      {text.checkProfile}
                      <Input
                        value={config.checkProfile ?? ""}
                        maxLength={64}
                        autoComplete="off"
                        spellCheck={false}
                        placeholder={text.checkProfilePlaceholder}
                        onChange={(event) =>
                          set("checkProfile", event.currentTarget.value)
                        }
                      />
                    </label>
                    <p className={hint}>{text.checkProfileHint}</p>
                  </div>
                </TriggerDisclosure>
              )}
            </div>
          )}
          {tooLong && (
            <p className="text-meta text-destructive" role="alert">
              {text.tooLong}
            </p>
          )}
        </fieldset>
      </div>
      <footer
        className="flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-border bg-popover px-4 py-3"
        data-bot-trigger-footer
      >
        {problem && (
          <p role="alert" className="mr-auto text-meta text-destructive">
            {problem}
          </p>
        )}
        <Button
          type="button"
          variant="outline"
          disabled={busy}
          onClick={onCancel}
        >
          {text.cancel}
        </Button>
        <Button type="submit" disabled={!valid || busy}>
          {initial ? text.save : text.savePaused}
        </Button>
      </footer>
    </form>
  );
}
