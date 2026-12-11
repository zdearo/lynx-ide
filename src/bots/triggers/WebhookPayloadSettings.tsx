import { useRef, useState } from "react";
import { BracketsCurlyIcon, PlusIcon, XIcon } from "@phosphor-icons/react";

import type {
  WebhookFilter,
  WebhookPayloadConfig,
  WebhookScalar,
} from "@/bindings";
import { TriggerDisclosure } from "@/bots/triggers/TriggerDisclosure";
import {
  compactWebhookPayload,
  defaultFilterValue,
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
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { cn } from "@/lib/utils";
import { webhookPayloadCopy as text } from "@/ui-copy/webhook-payload";

const empty: WebhookPayloadConfig = { filters: [], contextPaths: [] };
const hint = "text-meta leading-relaxed text-muted-foreground";
const select = "w-full min-w-0 bg-background text-nested";
const pathInput = "min-w-0 font-mono text-nested";

function ExamplePathInput({
  label,
  paths,
  placeholder,
  value,
  onChange,
}: {
  label: string;
  paths: string[];
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <div className="flex min-w-0 items-center gap-1.5">
      <Input
        aria-label={label}
        className={pathInput}
        autoComplete="off"
        spellCheck={false}
        placeholder={placeholder}
        value={value}
        onChange={(event) => onChange(event.currentTarget.value)}
      />
      {paths.length > 0 && (
        <Select value="" onValueChange={onChange}>
          <SelectTrigger
            className="w-auto shrink-0 gap-1.5"
            aria-label={text.chooseFromExample}
            title={text.chooseFromExample}
          >
            <BracketsCurlyIcon aria-hidden="true" className="size-4" />
          </SelectTrigger>
          <SelectContent position="popper" align="end">
            {paths.map((path) => (
              <SelectItem key={path} value={path}>
                {pathInExampleLabel(path)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </div>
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
  const [sample, setSample] = useState("");
  const [filterKeys, setFilterKeys] = useState(() =>
    config.filters.map((_, i) => i),
  );
  const nextFilterKey = useRef(config.filters.length);
  const sampleJson = parseWebhookSample(sample);
  const filterPaths = sampleJson ? webhookSamplePaths(sampleJson, false) : [];
  const contextPaths = sampleJson ? webhookSamplePaths(sampleJson, true) : [];
  const preview = sampleJson ? previewWebhookPayload(sampleJson, config) : null;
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

  return (
    <section
      className="min-w-0 rounded-md border border-border"
      data-webhook-payload-settings
    >
      <TriggerDisclosure title={text.title} summary={summary}>
        <Tabs defaultValue="filters">
          <TabsList aria-label={text.title} className="w-full">
            <TabsTrigger value="filters">{text.filters}</TabsTrigger>
            <TabsTrigger value="context">{text.context}</TabsTrigger>
            <TabsTrigger value="preview">{text.preview}</TabsTrigger>
          </TabsList>
          <TabsContent value="filters" className="grid min-w-0 gap-2">
            <p className={hint}>{text.filtersHelp}</p>
            {config.filters.map((filter, index) => (
              <div
                className="grid min-w-0 gap-2 rounded-md border border-border p-2"
                key={filterKeys[index]}
              >
                <div className="flex min-w-0 items-start gap-2">
                  <div className="min-w-0 flex-1">
                    <ExamplePathInput
                      label={text.filtersName(index + 1)}
                      paths={filterPaths}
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
                      setFilterKeys(filterKeys.filter((_, i) => i !== index));
                      update({
                        ...config,
                        filters: config.filters.filter((_, i) => i !== index),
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
                            : (filter.value ?? defaultFilterValue("string")),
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
                      {Object.entries(text.operators).map(([key, label]) => (
                        <SelectItem key={key} value={key}>
                          {label}
                        </SelectItem>
                      ))}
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
          </TabsContent>
          <TabsContent value="context" className="grid min-w-0 gap-2">
            <p className={hint}>{text.contextHelp}</p>
            {config.contextPaths.map((path, index) => (
              <div className="flex min-w-0 items-center gap-2" key={index}>
                <div className="min-w-0 flex-1">
                  <ExamplePathInput
                    label={text.contextName(index + 1)}
                    paths={contextPaths}
                    placeholder={text.contextPlaceholder}
                    value={path}
                    onChange={(next) =>
                      update({
                        ...config,
                        contextPaths: config.contextPaths.map((previous, i) =>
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
              disabled={config.contextPaths.length >= maxWebhookContextFields}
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
          </TabsContent>
          <TabsContent value="preview" className="grid min-w-0 gap-2">
            <p className={hint}>{text.sampleHint}</p>
            <Textarea
              aria-label={text.sample}
              className="font-mono"
              rows={3}
              spellCheck={false}
              placeholder={text.example}
              value={sample}
              onChange={(event) => setSample(event.currentTarget.value)}
            />
            {sample && !sampleJson && (
              <p role="status" className="text-meta text-destructive">
                {text.badSample}
              </p>
            )}
            {preview && (
              <section className="min-w-0 rounded-md border border-border p-2">
                <p role="status" className="text-nested font-medium">
                  {preview.match ? text.wouldRun : text.wouldNotRun}
                </p>
                {preview.match && (
                  <>
                    <p className={hint}>{text.receives}</p>
                    <pre className="mt-1 max-h-28 overflow-auto font-mono text-meta break-all whitespace-pre-wrap">
                      {JSON.stringify(preview.context, null, 2)}
                    </pre>
                  </>
                )}
              </section>
            )}
          </TabsContent>
        </Tabs>
        {!validWebhookPayload(config) && (
          <p role="alert" className="mt-2 text-meta text-destructive">
            {text.fixFields}
          </p>
        )}
      </TriggerDisclosure>
    </section>
  );
}
