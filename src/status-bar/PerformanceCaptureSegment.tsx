import { Circle, X } from "@phosphor-icons/react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { usePerformanceCaptureStore } from "@/settings/performance-capture-store";
import { copy } from "@/ui-copy";

const text = copy.settings.performance;

export function PerformanceCaptureSegment() {
  const enabled = usePerformanceCaptureStore((state) => state.enabled);
  const status = usePerformanceCaptureStore((state) => state.status);
  const operation = usePerformanceCaptureStore((state) => state.operation);
  if (!enabled || !status) return null;

  const action = status.active
    ? "stopAndExport"
    : status.hasData
      ? "exportReport"
      : "start";
  const actionLabel = status.active
    ? text.stopAndExport
    : status.hasData
      ? text.exportCapture
      : text.start;

  type Action = "stopAndExport" | "exportReport" | "discard" | "start";
  async function perform(action: Action) {
    const feedback = await usePerformanceCaptureStore.getState()[action]();
    if (feedback?.detail) {
      toast.error(feedback.message, { description: feedback.detail });
    } else if (feedback?.message === text.empty) {
      toast.info(feedback.message);
    } else if (feedback?.message === text.saved) {
      toast.success(feedback.message);
    }
  }

  return (
    <div
      role="group"
      aria-label={text.label}
      className="flex shrink-0 items-center gap-0.5 border-l border-sidebar-border pl-2"
    >
      {status.active && (
        <span
          role="status"
          className="flex items-center gap-1.5 whitespace-nowrap"
        >
          <Circle
            weight="fill"
            aria-hidden
            className="size-2 text-destructive"
          />
          <span className="max-[660px]:sr-only">{text.recordingShort}</span>
        </span>
      )}
      <Button
        variant="ghost"
        size="xs"
        className="h-5 px-1.5 text-meta focus-visible:ring-inset"
        disabled={Boolean(operation)}
        onClick={() => void perform(action)}
      >
        {actionLabel}
      </Button>
      {!status.active && status.hasData && (
        <Button
          variant="ghost"
          size="icon-xs"
          className="size-5 focus-visible:ring-inset"
          disabled={Boolean(operation)}
          aria-label={text.discard}
          title={text.discard}
          onClick={() => void perform("discard")}
        >
          <X aria-hidden />
        </Button>
      )}
    </div>
  );
}
