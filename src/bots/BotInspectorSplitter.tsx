import { useRef } from "react";
import {
  BOT_INSPECTOR_MIN_WIDTH,
  useBotInspector,
} from "@/bots/bot-inspector-store";
import { copy } from "@/ui-copy";

const text = copy.bots.activity;

export function BotInspectorSplitter({
  id,
  width,
  max,
  onDragChange,
}: {
  id: string;
  width: number;
  max: number;
  onDragChange: (dragging: boolean) => void;
}) {
  const drag = useRef<{ x: number; width: number; current: number } | null>(
    null,
  );
  return (
    <div
      role="separator"
      tabIndex={0}
      aria-label={text.resize}
      aria-orientation="vertical"
      aria-controls={id}
      aria-valuemin={BOT_INSPECTOR_MIN_WIDTH}
      aria-valuemax={max}
      aria-valuenow={width}
      aria-valuetext={`${width} px`}
      className="absolute inset-y-0 -left-1 z-10 w-2 touch-none cursor-col-resize outline-none hover:bg-ring/35 focus-visible:bg-ring/50"
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { x: event.clientX, width, current: width };
        onDragChange(true);
      }}
      onPointerMove={(event) => {
        const start = drag.current;
        if (start) {
          start.current = Math.min(
            max,
            Math.max(
              BOT_INSPECTOR_MIN_WIDTH,
              start.width + start.x - event.clientX,
            ),
          );
          useBotInspector.getState().resize(start.current, false);
        }
      }}
      onLostPointerCapture={() => {
        if (drag.current)
          useBotInspector.getState().resize(drag.current.current, true);
        drag.current = null;
        onDragChange(false);
      }}
      onKeyDown={(event) => {
        const step = event.shiftKey ? 40 : 12;
        const next =
          event.key === "ArrowLeft"
            ? width + step
            : event.key === "ArrowRight"
              ? width - step
              : event.key === "Home"
                ? BOT_INSPECTOR_MIN_WIDTH
                : event.key === "End"
                  ? max
                  : null;
        if (next === null) return;
        event.preventDefault();
        useBotInspector.getState().resize(Math.min(max, next), true);
      }}
    />
  );
}
