import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { pathInExampleLabel } from "@/bots/triggers/webhook-payload-model";
import { webhookPayloadCopy as text } from "@/ui-copy/webhook-payload";

const select = "w-full min-w-0 bg-background text-nested";
const pathInput = "min-w-0 font-mono text-nested";

export function PayloadPathControl({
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
