import { useEffect, useState, type ReactNode } from "react";

import { BotInspectorSplitter } from "@/bots/BotInspectorSplitter";
import { BOT_CHAT_MIN_WIDTH } from "@/bots/bot-inspector-store";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

const TRANSITION_DURATION = 200;

/** A full-height flex track. Only its width animates; the chat and header reflow in the same column. */
export function BotInspectorDock({
  id,
  label = copy.bots.activity.tab,
  open,
  width,
  max,
  children,
}: {
  id: string;
  label?: string;
  open: boolean;
  width: number;
  max: number;
  children: ReactNode;
}) {
  const [present, setPresent] = useState(open);
  const [dragging, setDragging] = useState(false);
  if (open && !present) setPresent(true);

  useEffect(() => {
    if (open || !present) return;
    // Keep the departing surface visible while the track closes, but remove
    // it from the keyboard and accessibility tree immediately.
    const timer = setTimeout(() => setPresent(false), TRANSITION_DURATION + 34);
    return () => clearTimeout(timer);
  }, [open, present]);

  return (
    <div
      data-bot-dock-track
      className={cn(
        "relative min-h-0 shrink-0 ease-out motion-reduce:transition-none",
        dragging ? "transition-none" : "transition-[width]",
      )}
      style={{
        width: open ? width : 0,
        maxWidth: `max(0px, calc(100% - ${BOT_CHAT_MIN_WIDTH}px))`,
        transitionDuration: `${TRANSITION_DURATION}ms`,
      }}
    >
      {open && (
        <BotInspectorSplitter
          id={id}
          width={width}
          max={max}
          onDragChange={setDragging}
        />
      )}
      {present && (
        <div className="relative h-full overflow-hidden">
          <aside
            id={id}
            aria-label={label}
            inert={!open}
            data-bot-inspector={open ? "docked" : undefined}
            className="absolute inset-y-0 left-0 flex min-h-0 flex-col border-l border-sidebar-border bg-sidebar text-sidebar-foreground"
            style={{ width }}
          >
            {children}
          </aside>
        </div>
      )}
    </div>
  );
}
