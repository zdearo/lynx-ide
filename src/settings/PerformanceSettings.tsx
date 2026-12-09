import { useEffect, useState } from "react";

import { commands, type PerformanceStatus } from "@/bindings";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/error-message";
import { syncPerformanceProbe } from "@/settings/performance-probe";
import { copy } from "@/ui-copy";

const text = copy.settings.performance;

export function PerformanceSettings() {
  const [status, setStatus] = useState<PerformanceStatus>();
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<{
    message: string;
    detail?: string;
  }>();

  useEffect(() => {
    let mounted = true;
    void commands
      .performanceStatus()
      .then((next) => {
        if (mounted) {
          syncPerformanceProbe(next);
          setStatus(next);
        }
      })
      .catch((error: unknown) => {
        if (mounted) {
          setFeedback({
            message: text.statusFailed,
            detail: errorMessage(error),
          });
        }
      });
    return () => {
      mounted = false;
    };
  }, []);

  async function setActive(active: boolean) {
    setBusy(true);
    setFeedback(undefined);
    try {
      const result = await commands.performanceSetActive(active);
      if (result.status === "error") throw result.error;
      syncPerformanceProbe(result.data);
      setStatus(result.data);
    } catch (error) {
      setFeedback({ message: text.changeFailed, detail: errorMessage(error) });
    } finally {
      setBusy(false);
    }
  }

  async function exportReport() {
    setBusy(true);
    setFeedback(undefined);
    try {
      const result = await commands.performanceExport();
      if (result.status === "error") throw result.error;
      if (result.data) setFeedback({ message: text.saved });
    } catch (error) {
      setFeedback({ message: text.exportFailed, detail: errorMessage(error) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <p className="text-nested text-muted-foreground">{text.description}</p>
      <p role="status" className="text-nested">
        {status?.active
          ? text.recording
          : status?.hasData
            ? text.stopped
            : status
              ? text.ready
              : null}
      </p>
      <div className="flex flex-wrap gap-2">
        <Button
          variant="outline"
          size="sm"
          disabled={!status || busy}
          onClick={() => void setActive(!status?.active)}
        >
          {status?.active ? text.stop : text.start}
        </Button>
        <Button
          variant={status?.active || status?.hasData ? "default" : "outline"}
          size="sm"
          disabled={(!status?.active && !status?.hasData) || busy}
          onClick={() => void exportReport()}
        >
          {text.export}
        </Button>
      </div>
      {feedback && (
        <p role={feedback.detail ? "alert" : "status"} className="text-nested">
          {feedback.message}
          {feedback.detail && ` · ${feedback.detail}`}
        </p>
      )}
    </>
  );
}
