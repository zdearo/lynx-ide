import { Button } from "@/components/ui/button";
import { windowScopeCopy } from "@/ui-copy/window-scope";

/** Shown when a window could not finish starting before its claims were confirmed. */
export function WindowStartupError({
  message,
  onRetry,
}: {
  message: string;
  onRetry: () => void;
}) {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 p-6 text-center">
      <h1 className="text-ui font-medium">{windowScopeCopy.startupTitle}</h1>
      <p className="max-w-md text-meta text-muted-foreground">{message}</p>
      <Button variant="outline" onClick={onRetry}>
        {windowScopeCopy.retry}
      </Button>
    </div>
  );
}
