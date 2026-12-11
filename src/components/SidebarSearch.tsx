import type { ComponentProps } from "react";
import { MagnifyingGlassIcon } from "@phosphor-icons/react";

import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

/** The single input surface shared by the Projects and Files sidebars. */
export function SidebarSearch({
  compact = false,
  ...props
}: Omit<ComponentProps<"input">, "type" | "className"> & {
  compact?: boolean;
}) {
  return (
    <div className="relative w-full min-w-0">
      <MagnifyingGlassIcon
        aria-hidden
        className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground"
      />
      <Input
        {...props}
        type="search"
        className={cn(
          "border-hairline bg-muted/35 pl-7 text-nested shadow-none focus-visible:bg-muted/60 dark:bg-muted/35 dark:focus-visible:bg-muted/60",
          compact ? "h-7" : "h-[34px]",
        )}
      />
    </div>
  );
}
