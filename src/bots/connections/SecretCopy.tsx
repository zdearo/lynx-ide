import { useId } from "react";
import { CopyIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Input } from "@/components/ui/input";
import { copy } from "@/ui-copy";

const text = copy.bots.connections;

export function SecretCopy({
  label,
  copyLabel,
  value,
  privateValue,
}: {
  label: string;
  copyLabel: string;
  value: string;
  privateValue?: boolean;
}) {
  const field = useId();
  async function copyValue() {
    try {
      await navigator.clipboard.writeText(value);
      toast.success(text.copied);
    } catch {
      toast.error(text.copyFailed);
    }
  }
  return (
    <div className="grid min-w-0 gap-1 text-meta">
      <label htmlFor={field}>{label}</label>
      <span className="flex min-w-0 items-center gap-1">
        <Input
          id={field}
          type={privateValue ? "password" : "text"}
          name={privateValue ? "webhook-secret" : "webhook-url"}
          value={value}
          onFocus={(event) => event.currentTarget.select()}
          readOnly
          className="min-w-0 font-mono"
        />
        <TooltipIconButton
          label={copyLabel}
          size="icon-sm"
          onClick={() => void copyValue()}
        >
          <CopyIcon />
        </TooltipIconButton>
      </span>
    </div>
  );
}
