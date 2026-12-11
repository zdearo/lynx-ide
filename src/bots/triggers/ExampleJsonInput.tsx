import { useId } from "react";

import { Textarea } from "@/components/ui/textarea";
import { webhookPayloadCopy as text } from "@/ui-copy/webhook-payload";

const hint = "text-meta leading-relaxed text-muted-foreground";

export function ExampleJsonInput({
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
