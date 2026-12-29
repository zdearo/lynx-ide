import { useEffect, useState, type ReactNode } from "react";

import { cn } from "@/lib/utils";

const TRANSITION_DURATION = 200;

/**
 * A side panel's place in the row, with the motion of the bot inspector: only the width animates, and the
 * content keeps its own width, pinned to the inner edge, so it slides out with the track.
 */
export function SidebarTrack({
  open,
  side,
  widthClass,
  children,
  ...props
}: {
  open: boolean;
  side: "left" | "right";
  /** The width of the panel when open, as a class, so it can follow breakpoints. */
  widthClass: string;
  /** `present` stays true while the panel closes, so there is something to see leaving. */
  children: (present: boolean) => ReactNode;
} & Omit<React.ComponentProps<"div">, "children">) {
  const [present, setPresent] = useState(open);
  if (open && !present) setPresent(true);

  useEffect(() => {
    if (open || !present) return;
    const timer = setTimeout(() => setPresent(false), TRANSITION_DURATION + 34);
    return () => clearTimeout(timer);
  }, [open, present]);

  return (
    <div
      {...props}
      data-sidebar-track
      className={cn(
        "relative min-h-0 shrink-0 overflow-hidden transition-[width,height,margin] duration-200 ease-out motion-reduce:transition-none",
        // Closed, it also gives back the gap beside it.
        open ? widthClass : side === "left" ? "w-0 -mr-1.5" : "w-0 -ml-1.5",
        !present && "invisible",
      )}
    >
      <div
        data-sidebar-content
        className={cn(
          "absolute inset-y-0 flex flex-col",
          side === "left" ? "right-0" : "left-0",
          widthClass,
        )}
      >
        {children(present)}
      </div>
    </div>
  );
}
