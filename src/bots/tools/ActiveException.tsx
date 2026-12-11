import type { ReactNode } from "react";

import { Button } from "@/components/ui/button";
import { botExecutionCopy as text } from "@/ui-copy/bot-execution";

export function ActiveException({
  icon,
  name,
  identity,
  status,
  revokeLabel,
  disabled,
  onRevoke,
}: {
  icon: ReactNode;
  name: string;
  identity?: string;
  status: string;
  revokeLabel: string;
  disabled: boolean;
  onRevoke: () => void;
}) {
  return (
    <li className="flex min-w-0 items-center gap-2 px-2.5 py-1.5">
      <span
        aria-hidden="true"
        className="shrink-0 text-muted-foreground [&>svg]:size-4"
      >
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <p className="truncate text-ui font-medium" title={name}>
          {name}
        </p>
        {identity && (
          <p
            className="truncate text-meta text-muted-foreground"
            title={identity}
          >
            {identity}
          </p>
        )}
      </div>
      <span className="max-w-24 text-right text-meta text-muted-foreground sm:max-w-none">
        {status}
      </span>
      <Button
        aria-label={revokeLabel}
        disabled={disabled}
        variant="ghost"
        size="xs"
        onClick={onRevoke}
      >
        {text.revoke}
      </Button>
    </li>
  );
}
