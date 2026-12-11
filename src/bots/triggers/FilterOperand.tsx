import type { WebhookScalar } from "@/bindings";
import { defaultFilterValue } from "@/bots/triggers/webhook-payload-model";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { webhookPayloadCopy as text } from "@/ui-copy/webhook-payload";

const select = "w-full min-w-0 bg-background text-nested";

export function FilterOperand({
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
