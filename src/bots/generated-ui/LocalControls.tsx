import { useContext, useId, type ReactNode } from "react";
import {
  CaretDownIcon,
  CaretRightIcon,
  CheckIcon,
  CopyIcon,
} from "@phosphor-icons/react";
import {
  Collapsible,
  CollapsiblePanel,
  CollapsibleTrigger,
} from "@ui-sdk/react/collapsible";
import { Input } from "@ui-sdk/react/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectItemText,
  SelectList,
  SelectTrigger,
  SelectValue,
} from "@ui-sdk/react/select";
import { Checkbox, CheckboxIndicator } from "@ui-sdk/react/checkbox";
import { NumberInput, NumberInputControl } from "@ui-sdk/react/number-input";
import {
  Slider,
  SliderControl,
  SliderIndicator,
  SliderThumb,
  SliderTrack,
} from "@ui-sdk/react/slider";
import { Switch, SwitchThumb } from "@ui-sdk/react/switch";
import { toast } from "sonner";

import type { PropsOf } from "@/bots/generated-ui/catalog";
import { LocalUiContext } from "@/bots/generated-ui/local-context";
import { Button } from "@/components/ui/button";
import { copy } from "@/ui-copy";

const CONTROL =
  "shrink-0 outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";

export function LocalCheckbox({ label, bind }: PropsOf<"Checkbox">) {
  const { state, set, interactive } = useContext(LocalUiContext);
  return (
    <label className="flex w-fit items-center gap-2">
      <Checkbox
        aria-label={label}
        className={`${CONTROL} grid size-4 place-items-center rounded-sm border border-input aria-checked:border-primary aria-checked:bg-primary aria-checked:text-primary-foreground`}
        checked={state[bind.slice(1)] === true}
        disabled={!interactive}
        onCheckedChange={(checked) => set(bind, checked === true)}
      >
        <CheckboxIndicator>
          <CheckIcon aria-hidden className="size-3" />
        </CheckboxIndicator>
      </Checkbox>
      {label}
    </label>
  );
}

export function LocalSwitch({ label, bind }: PropsOf<"Switch">) {
  const { state, set, interactive } = useContext(LocalUiContext);
  const checked = state[bind.slice(1)] === true;
  return (
    <label className="flex w-fit items-center gap-2">
      <Switch
        aria-label={label}
        checked={checked}
        disabled={!interactive}
        onCheckedChange={(value) => set(bind, value)}
        className={`${CONTROL} inline-flex h-5 w-9 items-center rounded-full bg-muted px-0.5 aria-checked:bg-primary`}
      >
        <SwitchThumb
          className={`block size-4 rounded-full bg-background ${checked ? "translate-x-4" : ""}`}
        />
      </Switch>
      {label}
    </label>
  );
}

export function LocalInput({ label, bind, placeholder }: PropsOf<"Input">) {
  const { state, set, interactive } = useContext(LocalUiContext);
  const id = useId();
  return (
    <div className="grid min-w-0 gap-1 text-meta">
      <label htmlFor={id}>{label}</label>
      <Input
        id={id}
        value={String(state[bind.slice(1)])}
        placeholder={placeholder}
        disabled={!interactive}
        maxLength={4000}
        onValueChange={(next) => set(bind, next)}
        className={`${CONTROL} min-w-0 rounded-md border border-input bg-background px-2 py-1`}
      />
    </div>
  );
}

export function LocalSelect({ label, bind, options }: PropsOf<"Select">) {
  const { state, set, interactive } = useContext(LocalUiContext);
  const value = String(state[bind.slice(1)]);
  return (
    <Select<string>
      value={value || null}
      onValueChange={(next) => set(bind, next ?? "")}
    >
      <SelectTrigger
        aria-label={label}
        disabled={!interactive}
        className={`${CONTROL} flex items-center gap-2 rounded-md border border-input bg-background px-2 py-1 text-meta`}
      >
        <SelectValue placeholder={label}>{value || label}</SelectValue>
        <CaretDownIcon aria-hidden className="size-3 text-muted-foreground" />
      </SelectTrigger>
      <SelectContent
        alignItemWithTrigger={false}
        sideOffset={4}
        className="z-50 max-h-56 min-w-28 overflow-auto rounded-md border border-border bg-popover p-1 text-meta text-popover-foreground shadow-md"
      >
        <SelectList>
          {options.map((option) => (
            <SelectItem
              key={option}
              value={option}
              className="cursor-default rounded-sm px-2 py-1 data-highlighted:bg-accent data-selected:font-medium"
            >
              <SelectItemText>{option}</SelectItemText>
            </SelectItem>
          ))}
        </SelectList>
      </SelectContent>
    </Select>
  );
}

export function LocalDisclosure({
  label,
  initiallyOpen,
  children,
}: PropsOf<"Collapsible"> & { children: ReactNode }) {
  return (
    <Collapsible defaultOpen={initiallyOpen}>
      <CollapsibleTrigger
        className={`${CONTROL} group/disclosure flex w-fit items-center gap-1.5 rounded-sm text-meta text-muted-foreground hover:text-foreground`}
      >
        <CaretRightIcon
          aria-hidden
          className="size-3 group-aria-expanded/disclosure:rotate-90"
        />
        {label}
      </CollapsibleTrigger>
      <CollapsiblePanel className="mt-1.5 border-l border-border pl-3">
        {children}
      </CollapsiblePanel>
    </Collapsible>
  );
}

export function LocalNumber({
  label,
  bind,
  min,
  max,
  step,
}: PropsOf<"NumberInput">) {
  const { state, set, interactive } = useContext(LocalUiContext);
  return (
    <NumberInput
      value={Number(state[bind.slice(1)])}
      min={min}
      max={max}
      step={step}
      disabled={!interactive}
      onValueChange={(value) => {
        if (value !== null) set(bind, value);
      }}
    >
      <NumberInputControl
        aria-label={label}
        className={`${CONTROL} h-7 w-24 max-w-full rounded-md border border-input bg-background px-2 text-right text-meta tabular-nums`}
      />
    </NumberInput>
  );
}

export function LocalSlider({
  label,
  bind,
  min,
  max,
  step,
  unit,
}: PropsOf<"Slider">) {
  const { state, set, interactive } = useContext(LocalUiContext);
  const value = Number(state[bind.slice(1)]);
  return (
    <Slider<number>
      value={value}
      min={min}
      max={max}
      step={step}
      disabled={!interactive}
      onValueChange={(next) => set(bind, next)}
      className="min-w-0"
    >
      <div className="mb-1 flex justify-between gap-3 text-meta">
        <span>{label}</span>
        <span className="tabular-nums">
          {value}
          {unit ? ` ${unit}` : ""}
        </span>
      </div>
      <SliderControl className="relative flex h-6 touch-none items-center">
        <SliderTrack className="relative h-1.5 w-full rounded-full bg-muted">
          <SliderIndicator className="absolute h-full rounded-full bg-primary" />
          <SliderThumb
            index={0}
            aria-label={label}
            className="size-4 rounded-full border border-border bg-foreground focus-within:ring-2 focus-within:ring-ring"
          />
        </SliderTrack>
      </SliderControl>
    </Slider>
  );
}

export function LocalValue({
  label,
  value,
  currency,
  locale,
  unit,
  digits,
}: PropsOf<"Value">) {
  const formatted =
    typeof value === "number"
      ? new Intl.NumberFormat(locale, {
          maximumFractionDigits: digits,
          ...(currency
            ? { style: "currency", currency, minimumFractionDigits: digits }
            : {}),
        }).format(value)
      : value;
  return (
    <dl className="min-w-0">
      <dt className="text-meta text-muted-foreground">{label}</dt>
      <dd className="mt-0.5 text-base font-semibold tabular-nums">
        {formatted}
        {unit ? ` ${unit}` : ""}
      </dd>
    </dl>
  );
}

export function LocalCopy({ label, text }: PropsOf<"Copy">) {
  const { interactive } = useContext(LocalUiContext);
  async function copyText() {
    try {
      await navigator.clipboard.writeText(text);
      toast.success(copy.bots.chat.copied);
    } catch {
      toast.error(copy.bots.chat.copyFailed);
    }
  }
  return (
    <Button
      type="button"
      variant="outline"
      size="sm"
      disabled={!interactive}
      onClick={() => void copyText()}
    >
      <CopyIcon aria-hidden />
      {label}
    </Button>
  );
}
