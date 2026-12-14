import { MonitorIcon } from "@phosphor-icons/react";

import { windowScopeCopy } from "@/ui-copy/window-scope";
import { MAIN_WINDOW_LABEL } from "@/windows/window-identity";
import { useWindowStore } from "@/windows/window-store";

/** Marker shown in the main tree for something that now lives in another window. */
export function WindowOwnerBadge({
  owner,
  className,
}: {
  owner: string | null | undefined;
  className?: string;
}) {
  const windows = useWindowStore((state) => state.windows);
  if (!owner || owner === MAIN_WINDOW_LABEL) return null;
  const number = windows.find((window) => window.label === owner)?.number;
  const label = windowScopeCopy.inWindow(number, owner);
  return (
    <span
      data-window-owner={owner}
      title={label}
      className={`inline-flex shrink-0 items-center gap-0.5 text-meta text-muted-foreground ${className ?? ""}`}
    >
      <MonitorIcon aria-hidden className="size-3" />
      {number !== undefined && (
        <span aria-hidden>{windowScopeCopy.windowNumber(number)}</span>
      )}
      <span className="sr-only">{label}</span>
    </span>
  );
}
