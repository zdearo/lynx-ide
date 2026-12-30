import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

/** Opens and closes its content with the height following. */
export function Reveal({
  open,
  children,
}: {
  open: boolean;
  children: ReactNode;
}) {
  return (
    <div
      inert={!open}
      className={cn(
        "grid grid-cols-1 transition-[grid-template-rows,opacity] duration-300 ease-out motion-reduce:transition-none",
        open ? "grid-rows-[1fr] opacity-100" : "grid-rows-[0fr] opacity-0",
      )}
    >
      <div className="min-h-0 overflow-hidden">{children}</div>
    </div>
  );
}

/** How a line that just arrived comes in. */
export const ENTER =
  "animate-in fade-in slide-in-from-bottom-1 duration-300 motion-reduce:animate-none";
