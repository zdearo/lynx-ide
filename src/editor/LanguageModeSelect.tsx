import { useState } from "react";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  LANGUAGE_OPTIONS,
  languageLabel,
  languageNameFor,
  type LanguageMode,
} from "@/editor/file-language";
import { copy } from "@/ui-copy";

export function LanguageModeSelect({
  path,
  mode,
  onChange,
}: {
  path: string;
  mode: LanguageMode;
  onChange: (mode: LanguageMode) => void;
}) {
  const auto = languageNameFor(path);
  const [open, setOpen] = useState(false);
  const text = copy.editor.language;
  const autoLabel = text.automatic(auto ? languageLabel(auto) : text.plain);
  return (
    <Select
      open={open}
      onOpenChange={setOpen}
      value={mode}
      onValueChange={(value) => {
        if (value === "auto" || value === "plain") onChange(value);
        else {
          const option = LANGUAGE_OPTIONS.find(({ id }) => id === value);
          if (option) onChange(option.id);
        }
      }}
    >
      <SelectTrigger
        size="sm"
        aria-label={text.label}
        title={text.label}
        className="h-6 max-w-40 shrink-0 text-meta data-[size=sm]:h-6"
      >
        <SelectValue>
          {mode === "auto"
            ? autoLabel
            : mode === "plain"
              ? text.plain
              : languageLabel(mode)}
        </SelectValue>
      </SelectTrigger>
      {open && (
        <SelectContent position="popper" align="end">
          <SelectItem value="auto">{autoLabel}</SelectItem>
          <SelectItem value="plain">{text.plain}</SelectItem>
          {LANGUAGE_OPTIONS.map(({ id, label }) => (
            <SelectItem key={id} value={id}>
              {label}
            </SelectItem>
          ))}
        </SelectContent>
      )}
    </Select>
  );
}
