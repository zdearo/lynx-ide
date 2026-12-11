import { useEffect, useState } from "react";
import { CaretDownIcon } from "@phosphor-icons/react";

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
  normalizeTrigger,
  selectSource,
  sourceName,
  triggerTooLong,
} from "@/bots/triggers/trigger-model";
import { Button } from "@/components/ui/button";
import { DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { unwrap } from "@/lib/ipc-result";
import { botTriggers as text } from "@/ui-copy/bot-triggers";

const hint = "text-meta leading-relaxed text-muted-foreground";
const labelClass = "grid min-w-0 gap-1.5 text-nested font-medium";
const selectClass =
  "h-8 w-full min-w-0 appearance-none rounded-md border border-input bg-background pl-2.5 pr-7 text-ui font-normal outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:opacity-50";

function SelectArrow() {
  return (
    <CaretDownIcon
      aria-hidden="true"
      className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
    />
  );
}

export function BotTriggerForm({
  botId,
  initial,
  sources,
  busy,
  onCancel,
  onSave,
}: {
  botId: string;
  initial?: TriggerView;
  sources: TriggerSource[];
  busy: boolean;
  onCancel: () => void;
  onSave: (config: TriggerConfig) => void;
}) {
  const [config, setConfig] = useState<TriggerConfig>(() => {
    if (initial) return initial.config;
    return selectSource(
      blankTrigger(),
      sources.length === 1 ? sources[0] : undefined,
    );
  });
  const [skills, setSkills] = useState<ManagedBotSkill[] | null>(null);
  const [skillError, setSkillError] = useState(false);
  useEffect(() => {
    let active = true;
    void unwrap(commands.botsSkillsInventory(botId)).then(
      (rows) => {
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

  const source = sources.find((row) => row.id === config.sourceId);
  const choices = eventOptions(source);
  const branchFilters = allowsBranch(config.events);
  const prFilters = allowsPrFilters(config.events);
  const invalidSkill =
    config.skill !== null &&
    !skills?.some((skill) => skill.name === config.skill);
  const outgoing = normalizeTrigger(config);
  const tooLong = triggerTooLong(outgoing);
  const valid =
    !!outgoing.name &&
    (!!outgoing.instructions || !!outgoing.skill) &&
    !tooLong &&
    !!source &&
    config.events.length > 0 &&
    config.events.every((event) => choices.includes(event)) &&
    !invalidSkill;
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

  return (
    <form
      className="grid min-w-0 gap-3"
      data-bot-trigger-form
      onSubmit={(event) => {
        event.preventDefault();
        if (valid && !busy) onSave(outgoing);
      }}
    >
      <fieldset disabled={busy} className="grid min-w-0 gap-3">
        <label className={labelClass}>
          {text.name}
          <Input
            value={config.name}
            placeholder={text.namePlaceholder}
            required
            onChange={(event) => set("name", event.currentTarget.value)}
          />
        </label>
        <label className={labelClass}>
          {text.source}
          <span className="relative min-w-0">
            <select
              className={selectClass}
              value={config.sourceId}
              required
              onChange={(event) => {
                const next = sources.find(
                  (row) => row.id === event.currentTarget.value,
                );
                setConfig((old) => selectSource(old, next));
              }}
            >
              <option value="">{text.chooseSource}</option>
              {!source && config.sourceId && (
                <option value={config.sourceId} disabled>
                  {text.sourceUnavailable}
                </option>
              )}
              {sources.map((row) => (
                <option value={row.id} key={row.id}>
                  {sourceName(row)}
                </option>
              ))}
            </select>
            <SelectArrow />
          </span>
        </label>
        {source && !source.active && (
          <p className={hint}>{text.selectedSourcePaused}</p>
        )}
        {choices.length > 0 && (
          <fieldset className="grid gap-1.5 rounded-md border border-sidebar-border p-2.5">
            <legend className="-ml-0.5 px-0.5 text-nested font-medium">
              {text.events}
            </legend>
            {choices.map((event) => (
              <label key={event} className="flex items-center gap-2 text-ui">
                <input
                  type="checkbox"
                  checked={config.events.includes(event)}
                  className="size-3.5 shrink-0 accent-primary"
                  onChange={(change) =>
                    setEvent(event, change.currentTarget.checked)
                  }
                />
                {text.labels[event]}
              </label>
            ))}
            {!config.events.length && <p className={hint}>{text.eventsHint}</p>}
          </fieldset>
        )}
        {branchFilters && (
          <details
            open={Boolean(
              initial?.config.targetBranch ||
              initial?.config.label ||
              initial?.config.ignoreDrafts,
            )}
            className="rounded-md border border-sidebar-border px-2.5 py-2"
          >
            <summary className="cursor-pointer text-nested font-medium">
              {text.filters}
            </summary>
            <div className="mt-2.5 grid gap-2.5">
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
              <p className={hint}>{text.targetBranchHint}</p>
              {prFilters ? (
                <>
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
                  <label className="flex items-center gap-2 text-ui">
                    <input
                      type="checkbox"
                      className="size-3.5 shrink-0 accent-primary"
                      checked={config.ignoreDrafts}
                      onChange={(event) =>
                        set("ignoreDrafts", event.currentTarget.checked)
                      }
                    />
                    {text.ignoreDrafts}
                  </label>
                </>
              ) : (
                <p className={hint}>{text.prFiltersHint}</p>
              )}
            </div>
          </details>
        )}
        {prFilters && (
          <details
            open={Boolean(
              initial?.config.allowPublish || initial?.config.checkProfile,
            )}
            className="rounded-md border border-sidebar-border px-2.5 py-2"
          >
            <summary className="cursor-pointer text-nested font-medium">
              {text.prCapabilities}
            </summary>
            <div className="mt-2.5 grid gap-2.5">
              <div className="grid gap-1.5">
                <label className="flex items-center gap-2 text-ui">
                  <input
                    type="checkbox"
                    className="size-3.5 shrink-0 accent-primary"
                    checked={config.allowPublish === true}
                    onChange={(event) =>
                      set("allowPublish", event.currentTarget.checked)
                    }
                  />
                  {text.allowPublish}
                </label>
                <p className={hint}>{text.publishHint}</p>
              </div>
              <div className="grid gap-1.5">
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
            </div>
          </details>
        )}
        <label className={labelClass}>
          {text.instructions}
          <Textarea
            value={config.instructions}
            rows={4}
            required={!config.skill}
            placeholder={text.instructionsPlaceholder}
            onChange={(event) => set("instructions", event.currentTarget.value)}
          />
        </label>
        <label className={labelClass}>
          {text.skill}
          <span className="relative min-w-0">
            <select
              className={selectClass}
              value={config.skill ?? ""}
              onChange={(event) =>
                set("skill", event.currentTarget.value || null)
              }
            >
              <option value="">{text.noneSkill}</option>
              {invalidSkill && (
                <option value={config.skill ?? ""} disabled>
                  {config.skill} · {text.unavailableSkill}
                </option>
              )}
              {skills?.map((skill) => (
                <option value={skill.name} key={skill.name}>
                  {skill.name}
                </option>
              ))}
            </select>
            <SelectArrow />
          </span>
        </label>
        <p className={hint}>{text.instructionsHint}</p>
        {tooLong && (
          <p className="text-meta text-destructive" role="alert">
            {text.tooLong}
          </p>
        )}
        {skillError ? (
          <p className={hint}>{text.skillError}</p>
        ) : !skills ? (
          <p className={hint}>{text.loadingSkills}</p>
        ) : invalidSkill ? (
          <p className={hint}>{text.selectedSkillHint}</p>
        ) : null}
      </fieldset>
      <DialogFooter>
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
      </DialogFooter>
    </form>
  );
}
