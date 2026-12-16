import type { ReactNode } from "react";
import { ArrowUpRightIcon, CheckCircleIcon } from "@phosphor-icons/react";
import { cn } from "@/lib/utils";

/** Existing nodes are actions, not choices that would create another member. */
export function MemberChoice({
  icon,
  name,
  detail,
  selected,
  disabled,
  onPick,
  action,
}: {
  icon: ReactNode;
  name: string;
  detail: string;
  selected: boolean;
  disabled?: boolean;
  onPick: () => void;
  action?: string;
}) {
  return (
    <button
      type="button"
      aria-pressed={action ? undefined : selected}
      disabled={disabled}
      onClick={onPick}
      className={cn(
        "flex min-w-0 items-center gap-3 rounded-lg border px-3 py-3.5 text-left transition-colors focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-55",
        selected
          ? "border-primary/70 bg-primary/10"
          : "border-border bg-card enabled:hover:border-muted-foreground/60 enabled:hover:bg-muted",
      )}
    >
      <span aria-hidden className="grid size-7 shrink-0 place-items-center">
        {icon}
      </span>
      <span className="grid min-w-0 flex-1 gap-0.5">
        <span className="truncate text-ui font-semibold" title={name}>
          {name}
        </span>
        <span
          className={cn(
            "truncate text-nested",
            action ? "text-primary" : "text-muted-foreground",
          )}
          title={detail}
        >
          {action ?? detail}
        </span>
      </span>
      {action ? (
        <ArrowUpRightIcon
          aria-hidden
          className="size-4 shrink-0 text-primary"
        />
      ) : (
        selected && (
          <CheckCircleIcon
            aria-hidden
            weight="fill"
            className="size-4 shrink-0 text-primary"
          />
        )
      )}
    </button>
  );
}
