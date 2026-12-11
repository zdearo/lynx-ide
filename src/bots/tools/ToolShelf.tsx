import { CaretRightIcon, PlusIcon } from "@phosphor-icons/react";
import type { ReactNode } from "react";

import { TooltipIconButton } from "@/components/TooltipIconButton";

export function ToolShelf({
  title,
  add,
  count,
  disabled,
  onAdd,
  children,
}: {
  title: string;
  add: string;
  count?: number;
  disabled?: boolean;
  onAdd: () => void;
  children: ReactNode;
}) {
  return (
    <section aria-label={title} className="min-w-0">
      <header className="mb-1.5 flex min-w-0 items-center gap-2 px-1">
        <h3 className="truncate text-ui font-medium">{title}</h3>
        {(count ?? 0) > 0 && (
          <span className="text-meta tabular-nums text-muted-foreground">
            {count}
          </span>
        )}
        <TooltipIconButton
          label={add}
          className="ml-auto"
          disabled={disabled}
          onClick={onAdd}
        >
          <PlusIcon />
        </TooltipIconButton>
      </header>
      {children}
    </section>
  );
}

export function ToolShelfRow({
  icon,
  label,
  info,
  action,
  onOpen,
}: {
  icon: ReactNode;
  label: string;
  info: string;
  action?: ReactNode;
  onOpen: (button: HTMLButtonElement) => void;
}) {
  return (
    <li className="flex min-w-0 items-center gap-1 px-1.5 first:rounded-t-md last:rounded-b-md hover:bg-sidebar-accent/50">
      <button
        type="button"
        className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-1.5 py-2 text-left focus-visible:outline-2 focus-visible:outline-ring"
        onClick={(event) => onOpen(event.currentTarget)}
      >
        <span
          aria-hidden="true"
          className="shrink-0 text-muted-foreground [&>svg]:size-4"
        >
          {icon}
        </span>
        <span
          className="min-w-0 flex-1 truncate text-nested font-medium"
          title={label}
        >
          {label}
        </span>
        <span className="shrink-0 text-meta text-muted-foreground">{info}</span>
        <CaretRightIcon
          aria-hidden="true"
          className="size-3 shrink-0 text-muted-foreground"
        />
      </button>
      {action}
    </li>
  );
}
