import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  CheckSquareIcon,
  PlusIcon,
  SquareIcon,
  XIcon,
} from "@phosphor-icons/react";

import type {
  WebhookFilter,
  WebhookPayloadConfig,
  WebhookScalar,
} from "@/bindings";
import { TriggerDisclosure } from "@/bots/triggers/TriggerDisclosure";
import {
  compactWebhookPayload,
  defaultFilterValue,
  guidedContextFields,
  maxWebhookContextFields,
  maxWebhookFilters,
  parseWebhookSample,
  pathInExampleLabel,
  previewWebhookPayload,
  validWebhookPayload,
  webhookSamplePaths,
} from "@/bots/triggers/webhook-payload-model";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { cn } from "@/lib/utils";
import { webhookPayloadCopy as text } from "@/ui-copy/webhook-payload";

const empty: WebhookPayloadConfig = { filters: [], contextPaths: [] };
const hint = "text-meta leading-relaxed text-muted-foreground";
const select = "w-full min-w-0 bg-background text-nested";
const pathInput = "min-w-0 font-mono text-nested";

const steps = ["example", "filters", "context", "preview"] as const;
type PayloadStep = (typeof steps)[number];

function PayloadPathControl({
  label,
  paths,
  placeholder,
  value,
  onChange,
}: {
  label: string;
  paths?: readonly string[];
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
}) {
  if (paths) {
    const missing = value && !paths.includes(value);
    return (
      <Select value={value} onValueChange={onChange}>
        <SelectTrigger className={select} aria-label={label}>
          <SelectValue placeholder={text.chooseFromExample} />
        </SelectTrigger>
        <SelectContent position="popper" align="start">
          {missing && (
            <SelectItem value={value} disabled>
              {pathInExampleLabel(value)} · {text.notInExample}
            </SelectItem>
          )}
          {paths.map((path) => (
            <SelectItem key={path} value={path}>
              {pathInExampleLabel(path)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    );
  }
  return (
    <Input
      aria-label={label}
      className={pathInput}
      autoComplete="off"
      spellCheck={false}
      placeholder={placeholder}
      value={value}
      onChange={(event) => onChange(event.currentTarget.value)}
    />
  );
}

function ExampleJsonInput({
  value,
  parsed,
  help,
  onChange,
}: {
  value: string;
  parsed: Record<string, unknown> | undefined;
  help: string;
  onChange: (value: string) => void;
}) {
  const id = useId();
  return (
    <div className="grid min-w-0 gap-2">
      <p id={id} className={hint}>
        {help}
      </p>
      <Textarea
        aria-label={text.sample}
        aria-describedby={id}
        aria-invalid={(!!value && !parsed) || undefined}
        className="font-mono text-nested"
        rows={4}
        spellCheck={false}
        placeholder={text.example}
        value={value}
        onChange={(event) => onChange(event.currentTarget.value)}
      />
      {value && !parsed && (
        <p role="status" className="text-meta text-destructive">
          {text.badSample}
        </p>
      )}
    </div>
  );
}

function GuidedContext({
  paths,
  selected,
  onChange,
}: {
  paths: readonly string[];
  selected: string[];
  onChange: (paths: string[]) => void;
}) {
  const [search, setSearch] = useState("");
  const choices = guidedContextFields(paths, selected);
  const query = search.trim().toLowerCase();
  const matches = choices.filter(
    ({ path }) =>
      pathInExampleLabel(path).toLowerCase().includes(query) ||
      path.toLowerCase().includes(query),
  );
  return (
    <>
      <div className="flex flex-wrap items-baseline justify-between gap-1.5">
        <p className={hint}>{text.guidedContextHelp}</p>
        <span className={hint}>{text.fieldsSelected(selected.length)}</span>
      </div>
      {choices.length > 6 && (
        <Input
          aria-label={text.searchFields}
          placeholder={text.searchFields}
          value={search}
          onChange={(event) => setSearch(event.currentTarget.value)}
        />
      )}
      {matches.length ? (
        <ul
          className="grid max-h-40 min-w-0 grid-cols-1 gap-1 overflow-y-auto p-0.5 sm:grid-cols-2"
          aria-label={text.steps.context}
        >
          {matches.map(({ path, present }) => {
            const checked = selected.includes(path);
            const Icon = checked ? CheckSquareIcon : SquareIcon;
            return (
              <li className="min-w-0" key={path}>
                <Button
                  type="button"
                  size="sm"
                  variant={checked ? "secondary" : "outline"}
                  aria-pressed={checked}
                  disabled={
                    !checked && selected.length >= maxWebhookContextFields
                  }
                  className="h-auto min-h-8 w-full justify-start gap-1.5 px-2 py-1.5 text-left"
                  onClick={() =>
                    onChange(
                      checked
                        ? selected.filter((item) => item !== path)
                        : [...selected, path],
                    )
                  }
                >
                  <Icon
                    aria-hidden="true"
                    className="size-4 shrink-0 text-muted-foreground"
                    weight={checked ? "fill" : "regular"}
                  />
                  <span className="grid min-w-0 gap-0.5">
                    <span className="truncate text-nested" title={path}>
                      {pathInExampleLabel(path)}
                    </span>
                    {!present && (
                      <span className={hint}>{text.notInExample}</span>
                    )}
                  </span>
                </Button>
              </li>
            );
          })}
        </ul>
      ) : (
        <p className={hint}>
          {query ? text.noMatchingFields : text.noContextFields}
        </p>
      )}
    </>
  );
}

function FilterOperand({
  number,
  value,
  onChange,
}: {
  number: number;
  value: WebhookScalar | null | undefined;
  onChange: (value: WebhookScalar) => void;
}) {
  const kind = value?.kind ?? "string";
  return (
    <div className="grid min-w-0 grid-cols-[6rem_minmax(0,1fr)] items-start gap-2">
      <Select
        value={kind}
        onValueChange={(kind) =>
          onChange(defaultFilterValue(kind as WebhookScalar["kind"]))
        }
      >
        <SelectTrigger
          className={select}
          aria-label={text.filterTypeName(number)}
        >
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {Object.entries(text.types).map(([key, label]) => (
            <SelectItem key={key} value={key}>
              {label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      {value?.kind === "boolean" ? (
        <Select
          value={String(value.value)}
          onValueChange={(next) =>
            onChange({ kind: "boolean", value: next === "true" })
          }
        >
          <SelectTrigger
            className={select}
            aria-label={text.filterValueName(number)}
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="true">{text.trueValue}</SelectItem>
            <SelectItem value="false">{text.falseValue}</SelectItem>
          </SelectContent>
        </Select>
      ) : value?.kind === "number" ? (
        <Input
          aria-label={text.filterValueName(number)}
          inputMode="decimal"
          defaultValue={Number.isFinite(value.value) ? String(value.value) : ""}
          onChange={(event) => {
            const input = event.currentTarget.value.trim();
            const valid = /^-?(?:\d+(?:\.\d*)?|\.\d+)(?:e[-+]?\d+)?$/i.test(
              input,
            );
            onChange({ kind: "number", value: valid ? Number(input) : NaN });
          }}
        />
      ) : value?.kind === "null" ? null : (
        <Input
          aria-label={text.filterValueName(number)}
          value={value?.value ?? ""}
          placeholder={text.valuePlaceholder}
          onChange={(event) =>
            onChange({ kind: "string", value: event.currentTarget.value })
          }
        />
      )}
    </div>
  );
}

export function WebhookPayloadSettings({
  value,
  onChange,
}: {
  value: WebhookPayloadConfig | null | undefined;
  onChange: (value: WebhookPayloadConfig | null) => void;
}) {
  const config = value ?? empty;
  const [example, setExample] = useState("");
  const [testSample, setTestSample] = useState("");
  const [step, setStep] = useState<PayloadStep>("example");
  const [guided, setGuided] = useState(false);
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const focusOnStep = useRef(false);
  const [filterKeys, setFilterKeys] = useState(() =>
    config.filters.map((_, i) => i),
  );
  const nextFilterKey = useRef(config.filters.length);
  const selectedStep = steps.indexOf(step);

  useEffect(() => {
    if (focusOnStep.current) {
      focusOnStep.current = false;
      heading.current?.focus();
    }
  }, [step]);

  const exampleJson = useMemo(() => parseWebhookSample(example), [example]);
  const testJson = useMemo(() => parseWebhookSample(testSample), [testSample]);
  const filterPaths = useMemo(
    () => (exampleJson ? webhookSamplePaths(exampleJson, false) : []),
    [exampleJson],
  );
  const contextPaths = useMemo(
    () => (exampleJson ? webhookSamplePaths(exampleJson, true) : []),
    [exampleJson],
  );
  const sampleJson = guided ? exampleJson : testJson;
  const preview =
    step === "preview" && sampleJson
      ? previewWebhookPayload(sampleJson, value)
      : null;
  const filterValid =
    !config.filters.length ||
    validWebhookPayload({
      filters: config.filters,
      contextPaths: [],
    });
  const contextValid =
    !config.contextPaths.length ||
    validWebhookPayload({
      filters: [],
      contextPaths: config.contextPaths,
    });
  const summary =
    config.filters.length || config.contextPaths.length
      ? text.summary(config.filters.length, config.contextPaths.length)
      : text.none;
  function update(next: WebhookPayloadConfig) {
    onChange(compactWebhookPayload(next));
  }
  function updateFilter(index: number, filter: WebhookFilter) {
    update({
      ...config,
      filters: config.filters.map((previous, i) =>
        i === index ? filter : previous,
      ),
    });
  }

  function go(next: PayloadStep) {
    focusOnStep.current = true;
    setStep(next);
  }

  function start(withExample: boolean) {
    setGuided(withExample);
    if (withExample && config.contextPaths.includes("")) {
      // A blank manual row isn't a field and can't be selected from an example.
      update({ ...config, contextPaths: config.contextPaths.filter(Boolean) });
    }
    go("filters");
  }

  return (
    <section
      className="min-w-0 rounded-md border border-border"
      onKeyDown={(event) => {
        if (event.key === "Enter" && event.target instanceof HTMLInputElement)
          event.preventDefault();
      }}
      data-webhook-payload-settings
    >
      <TriggerDisclosure
        title={text.title}
        summary={summary}
        open={open}
        onOpenChange={setOpen}
        triggerRef={trigger}
      >
        <div className="grid min-w-0 gap-3">
          <ol
            aria-label={text.title}
            className="grid grid-cols-4 gap-1 border-b border-border pb-2"
          >
            {steps.map((name, index) => (
              <li
                key={name}
                aria-current={name === step ? "step" : undefined}
                className={cn(
                  "flex min-w-0 items-center justify-center gap-1 rounded-md px-1 py-1 text-meta",
                  index === selectedStep
                    ? "bg-muted font-medium text-foreground"
                    : "text-muted-foreground",
                )}
              >
                <span className="tabular-nums">{index + 1}</span>
                <span className="truncate">{text.steps[name]}</span>
              </li>
            ))}
          </ol>
          <div className="grid min-w-0 gap-2" data-webhook-step={step}>
            <h3 ref={heading} tabIndex={-1} className="sr-only">
              {text.steps[step]}
            </h3>
            {step === "example" && (
              <>
                <ExampleJsonInput
                  value={example}
                  parsed={exampleJson}
                  onChange={setExample}
                  help={text.sampleHint}
                />
                {exampleJson && (
                  <p role="status" className={hint}>
                    {filterPaths.length
                      ? text.fieldsFound(filterPaths.length)
                      : text.noExampleFields}
                  </p>
                )}
              </>
            )}
            {step === "filters" && (
              <>
                <p className={hint}>{text.filtersHelp}</p>
                {config.filters.map((filter, index) => (
                  <div
                    className="grid min-w-0 gap-2 rounded-md border border-border p-2"
                    key={filterKeys[index]}
                  >
                    <div className="flex min-w-0 items-start gap-2">
                      <div className="min-w-0 flex-1">
                        <PayloadPathControl
                          label={text.filtersName(index + 1)}
                          paths={guided ? filterPaths : undefined}
                          placeholder={text.filterPlaceholder}
                          value={filter.path}
                          onChange={(path) =>
                            updateFilter(index, { ...filter, path })
                          }
                        />
                      </div>
                      <TooltipIconButton
                        label={text.removeFilter(index + 1)}
                        variant="ghost"
                        onClick={() => {
                          setFilterKeys(
                            filterKeys.filter((_, i) => i !== index),
                          );
                          update({
                            ...config,
                            filters: config.filters.filter(
                              (_, i) => i !== index,
                            ),
                          });
                        }}
                      >
                        <XIcon aria-hidden="true" />
                      </TooltipIconButton>
                    </div>
                    <div
                      className={cn(
                        "grid min-w-0 items-start gap-2",
                        filter.op !== "exists" &&
                          "sm:grid-cols-[minmax(0,8.5rem)_minmax(0,1fr)]",
                      )}
                    >
                      <Select
                        value={filter.op}
                        onValueChange={(value) => {
                          const op = value as WebhookFilter["op"];
                          updateFilter(index, {
                            ...filter,
                            op,
                            value:
                              op === "exists"
                                ? null
                                : (filter.value ??
                                  defaultFilterValue("string")),
                          });
                        }}
                      >
                        <SelectTrigger
                          className={select}
                          aria-label={text.filterOpName(index + 1)}
                        >
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          {Object.entries(text.operators).map(
                            ([key, label]) => (
                              <SelectItem key={key} value={key}>
                                {label}
                              </SelectItem>
                            ),
                          )}
                        </SelectContent>
                      </Select>
                      {filter.op !== "exists" && (
                        <FilterOperand
                          number={index + 1}
                          value={filter.value}
                          onChange={(value) =>
                            updateFilter(index, { ...filter, value })
                          }
                        />
                      )}
                    </div>
                  </div>
                ))}
                <Button
                  className="justify-self-start"
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={config.filters.length >= maxWebhookFilters}
                  onClick={() => {
                    setFilterKeys([
                      ...filterKeys.slice(0, config.filters.length),
                      nextFilterKey.current++,
                    ]);
                    update({
                      ...config,
                      filters: [
                        ...config.filters,
                        {
                          path: "",
                          op: "equals",
                          value: defaultFilterValue("string"),
                        },
                      ],
                    });
                  }}
                >
                  <PlusIcon aria-hidden="true" />
                  {text.addFilter}
                </Button>
              </>
            )}
            {step === "context" &&
              (guided ? (
                <GuidedContext
                  paths={contextPaths}
                  selected={config.contextPaths}
                  onChange={(paths) =>
                    update({ ...config, contextPaths: paths })
                  }
                />
              ) : (
                <>
                  <p className={hint}>{text.manualContextHelp}</p>
                  {config.contextPaths.map((path, index) => (
                    <div
                      className="flex min-w-0 items-center gap-2"
                      key={index}
                    >
                      <div className="min-w-0 flex-1">
                        <PayloadPathControl
                          label={text.contextName(index + 1)}
                          placeholder={text.contextPlaceholder}
                          value={path}
                          onChange={(next) =>
                            update({
                              ...config,
                              contextPaths: config.contextPaths.map(
                                (previous, i) =>
                                  i === index ? next : previous,
                              ),
                            })
                          }
                        />
                      </div>
                      <TooltipIconButton
                        label={text.removeContext(index + 1)}
                        variant="ghost"
                        onClick={() =>
                          update({
                            ...config,
                            contextPaths: config.contextPaths.filter(
                              (_, i) => i !== index,
                            ),
                          })
                        }
                      >
                        <XIcon aria-hidden="true" />
                      </TooltipIconButton>
                    </div>
                  ))}
                  <Button
                    className="justify-self-start"
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={
                      config.contextPaths.length >= maxWebhookContextFields
                    }
                    onClick={() =>
                      update({
                        ...config,
                        contextPaths: [...config.contextPaths, ""],
                      })
                    }
                  >
                    <PlusIcon aria-hidden="true" />
                    {text.addContext}
                  </Button>
                </>
              ))}

            {step === "preview" && (
              <>
                {!guided && (
                  <ExampleJsonInput
                    value={testSample}
                    parsed={testJson}
                    onChange={setTestSample}
                    help={text.manualPreviewHint}
                  />
                )}
                {preview && (
                  <div className="grid min-w-0 gap-2">
                    <section className="grid gap-1 rounded-md border border-border px-2.5 py-2">
                      <h4 className={hint}>{text.filterResult}</h4>
                      <p role="status" className="text-nested font-medium">
                        {preview.match ? text.wouldRun : text.wouldNotRun}
                      </p>
                    </section>
                    <section className="grid min-w-0 gap-1.5 rounded-md border border-border px-2.5 py-2">
                      <h4 className="text-nested font-medium">
                        {text.receives}
                      </h4>
                      {!preview.match ? (
                        <p className={hint}>{text.notSent}</p>
                      ) : !config.contextPaths.length ? (
                        <p className={hint}>{text.noContext}</p>
                      ) : !Object.keys(preview.context).length ? (
                        <p className={hint}>{text.missingContext}</p>
                      ) : (
                        <pre className="max-h-28 min-w-0 overflow-auto font-mono text-meta break-all whitespace-pre-wrap">
                          {JSON.stringify(preview.context, null, 2)}
                        </pre>
                      )}
                    </section>
                  </div>
                )}
              </>
            )}
            {((step === "filters" && !filterValid) ||
              (step === "context" && !contextValid)) && (
              <p role="status" className="text-meta text-muted-foreground">
                {text.fixFields}
              </p>
            )}
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-2">
            {step === "example" ? (
              <>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => start(false)}
                >
                  {text.skipExample}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  disabled={!filterPaths.length}
                  onClick={() => start(true)}
                >
                  {text.useExample}
                </Button>
              </>
            ) : (
              <>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => go(steps[selectedStep - 1])}
                >
                  {text.back}
                </Button>
                {step === "preview" ? (
                  <Button
                    type="button"
                    size="sm"
                    onClick={() => {
                      setOpen(false);
                      trigger.current?.focus();
                    }}
                  >
                    {text.done}
                  </Button>
                ) : (
                  <Button
                    type="button"
                    size="sm"
                    disabled={step === "filters" ? !filterValid : !contextValid}
                    onClick={() => go(steps[selectedStep + 1])}
                  >
                    {step === "context" ? text.toPreview : text.continue}
                  </Button>
                )}
              </>
            )}
          </div>
        </div>
      </TriggerDisclosure>
    </section>
  );
}
