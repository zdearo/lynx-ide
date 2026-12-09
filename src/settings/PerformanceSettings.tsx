import { Button } from "@/components/ui/button";
import { SwitchSetting } from "@/settings/SettingFields";
import { usePerformanceCaptureStore } from "@/settings/performance-capture-store";
import { updateSettings } from "@/settings/update-settings";
import { useSettings } from "@/settings/use-settings";
import { copy } from "@/ui-copy";

const text = copy.settings.performance;

export function PerformanceSettings() {
  const { config, disabled } = useSettings();
  const enabled = usePerformanceCaptureStore((state) => state.enabled);
  const status = usePerformanceCaptureStore((state) => state.status);
  const operation = usePerformanceCaptureStore((state) => state.operation);
  const feedback = usePerformanceCaptureStore((state) => state.feedback);
  const initialize = usePerformanceCaptureStore((state) => state.initialize);
  const start = usePerformanceCaptureStore((state) => state.start);
  const stop = usePerformanceCaptureStore((state) => state.stop);
  const exportReport = usePerformanceCaptureStore(
    (state) => state.exportReport,
  );
  const discard = usePerformanceCaptureStore((state) => state.discard);
  const copyConnection = usePerformanceCaptureStore(
    (state) => state.copyConnection,
  );
  const pending = status && !status.active && status.hasData;

  if (!config) return null;
  const control = (
    <SwitchSetting
      id="performance-enabled"
      label={text.enable}
      hint={text.enableHint}
      checked={config.performance.enabled}
      disabled={disabled}
      onCommit={(enabled) =>
        updateSettings((latest) => ({
          ...latest,
          performance: { ...latest.performance, enabled },
        }))
      }
    />
  );
  if (!enabled) return control;

  return (
    <>
      {control}
      <p className="text-nested text-muted-foreground">{text.description}</p>
      <p role="status" className="text-nested">
        {status?.active
          ? text.recording
          : pending
            ? text.stopped
            : status
              ? text.ready
              : null}
      </p>
      <div className="flex flex-wrap gap-2">
        <Button
          variant="outline"
          size="sm"
          disabled={!status || Boolean(operation) || Boolean(pending)}
          onClick={() => void (status?.active ? stop() : start())}
        >
          {status?.active ? text.stop : text.start}
        </Button>
        <Button
          variant={status?.active || pending ? "default" : "outline"}
          size="sm"
          disabled={(!status?.active && !pending) || Boolean(operation)}
          onClick={() => void exportReport()}
        >
          {text.export}
        </Button>
        {pending && (
          <Button
            variant="ghost"
            size="sm"
            disabled={Boolean(operation)}
            onClick={() => void discard()}
          >
            {text.discard}
          </Button>
        )}
        {status?.active && (
          <Button
            variant="ghost"
            size="sm"
            disabled={Boolean(operation)}
            aria-describedby="performance-live-hint"
            onClick={() => void copyConnection()}
          >
            {text.connectionCopy}
          </Button>
        )}
        {!status && feedback?.detail && (
          <Button variant="ghost" size="sm" onClick={() => void initialize()}>
            {text.retry}
          </Button>
        )}
      </div>
      {status?.active && (
        <p
          id="performance-live-hint"
          className="text-nested text-muted-foreground"
        >
          {text.connectionHint}
          {/Windows/.test(navigator.userAgent) && ` ${text.connectionWindows}`}
        </p>
      )}
      {feedback && (
        <p role={feedback.detail ? "alert" : "status"} className="text-nested">
          {feedback.message}
          {feedback.detail && ` · ${feedback.detail}`}
        </p>
      )}
    </>
  );
}
