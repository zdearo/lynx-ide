import { Button } from "@/components/ui/button";
import { useConfigStore } from "@/config/config-store";
import { copy } from "@/ui-copy";

/** Shown instead of the app when the settings cannot be read: the app has no config to render with. */
export function ConfigLoadError({ message }: { message: string }) {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 p-6 text-center">
      <h1 className="text-ui font-medium">{copy.configLoadError.title}</h1>
      <p className="text-meta text-muted-foreground">{message}</p>
      <Button
        variant="outline"
        onClick={() => void useConfigStore.getState().load()}
      >
        {copy.configLoadError.retry}
      </Button>
    </div>
  );
}
