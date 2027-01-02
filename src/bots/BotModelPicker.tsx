import { useId } from "react";

import type { BotProvider } from "@/bots/bot-colors";
import { useBotModelCatalog } from "@/bots/use-bot-model-catalog";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { copy } from "@/ui-copy";

const DEFAULT = "engine-default";
const modelKey = (id: string) => `model:${id}`;

/** Shows provider-verified models and preserves a saved ID even if the provider no longer lists it. */
export function BotModelPicker({
  provider,
  host,
  value,
  onChange,
}: {
  provider: BotProvider;
  /** The SSH host whose CLI answers, for a bot that lives there. */
  host?: string;
  value: string;
  onChange: (model: string) => void;
}) {
  const text = copy.bots.modelCatalog;
  const engine = copy.bots.wizard.engine;
  const id = useId();
  const { catalog, reload } = useBotModelCatalog(provider, host);
  const models = catalog.state === "ready" ? catalog.models : [];
  const selected = models.find((model) => model.id === value);
  const kept = value !== "" && !selected;
  const state = catalog.state;
  const loading = state === "loading";
  const canReload =
    loading ||
    state === "ready" ||
    state === "unavailable" ||
    (state === "signedOut" && provider === "claude");
  const notice =
    state === "ready"
      ? models.length === 0
        ? text.empty
        : null
      : state === "unavailable"
        ? text.unavailable[provider]
        : state === "signedOut"
          ? text.signedOut[provider]
          : text[state];
  const selectedText = value
    ? (selected?.name ?? value)
    : engine.modelPlaceholder;
  const hint =
    selected?.description ??
    (kept && !loading
      ? text.unlistedHint
      : value === "" && state === "ready"
        ? provider === "chatgpt" && models[0]
          ? text.chatgptDefaultHint(models[0].name)
          : text.defaultHint
        : null);

  return (
    <div className="grid min-w-0 gap-1.5">
      <div className="flex items-center justify-between gap-2">
        <label htmlFor={id} className="text-meta text-muted-foreground">
          {engine.model}
        </label>
        {canReload && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="h-auto px-1 py-0.5 text-meta aria-disabled:opacity-50"
            aria-disabled={loading}
            onClick={() => {
              if (!loading) reload();
            }}
          >
            {text.reload}
          </Button>
        )}
      </div>
      <Select
        value={value === "" ? DEFAULT : modelKey(value)}
        onValueChange={(option) => {
          if (option === DEFAULT) onChange("");
          else {
            const model = models.find((model) => modelKey(model.id) === option);
            if (model) onChange(model.id);
          }
        }}
      >
        <SelectTrigger
          id={id}
          className="w-full min-w-0 text-ui *:data-[slot=select-value]:min-w-0"
          title={selectedText}
          aria-describedby={`${id}-catalog ${id}-hint`}
          aria-busy={loading}
        >
          <SelectValue>
            <span className="truncate">{selectedText}</span>
          </SelectValue>
        </SelectTrigger>
        <SelectContent
          position="popper"
          className="max-w-(--radix-select-trigger-width)"
        >
          <SelectItem value={DEFAULT}>{engine.modelPlaceholder}</SelectItem>
          {kept && <SelectItem value={modelKey(value)}>{value}</SelectItem>}
          {models.map((model) => (
            <SelectItem key={model.id} value={modelKey(model.id)}>
              <span className="truncate">{model.name}</span>
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <div
        id={`${id}-catalog`}
        role="status"
        className="text-meta text-muted-foreground empty:hidden"
      >
        {notice}
        {state === "unavailable" && catalog.detail && (
          <p className="break-words">{catalog.detail.slice(0, 240)}</p>
        )}
      </div>
      <p
        id={`${id}-hint`}
        className="break-words text-meta text-muted-foreground empty:hidden"
      >
        {hint}
      </p>
    </div>
  );
}
