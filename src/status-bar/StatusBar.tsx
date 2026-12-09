import { copy } from "@/ui-copy";
import { DaemonStatusSegment } from "@/status-bar/DaemonStatusSegment";
import { LspStatusSegment } from "@/status-bar/LspStatusSegment";
import { PerformanceCaptureSegment } from "@/status-bar/PerformanceCaptureSegment";
import { PlanUsageSegments } from "@/usage/PlanUsageSegments";

/** A low strip under the whole app. Plan limits sit left; status and capture sit right. */
export function StatusBar() {
  return (
    <footer
      aria-label={copy.statusBar.label}
      className="flex h-6 shrink-0 items-center justify-between gap-3 border-t border-sidebar-border bg-sidebar px-3 text-meta text-muted-foreground"
    >
      <PlanUsageSegments />
      <div className="ml-auto flex min-w-0 items-center gap-2 sm:gap-3">
        <DaemonStatusSegment />
        <LspStatusSegment />
        <PerformanceCaptureSegment />
      </div>
    </footer>
  );
}
