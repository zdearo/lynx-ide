import { useEffect, useState } from "react";

import { commands, type HostEngine } from "@/bindings";
import { useBrowserStore } from "@/browser/browser-store";
import { EngineProgressBar } from "@/browser/EngineProgressBar";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import { copy as appCopy } from "@/ui-copy";

/**
 * A worktree on an SSH host has its browser there. Covers its parent with the notice and the
 * install button while that machine has no engine; draws nothing otherwise.
 */
export function HostEngineGate({ worktreePath }: { worktreePath: string }) {
  const [engine, setEngine] = useState<HostEngine | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const text = appCopy.browser.engine;
  const remote = isSshWorktreeKey(worktreePath);

  useEffect(() => {
    if (!remote) return;
    let current = true;
    unwrap(commands.browserHostEngine(worktreePath)).then(
      (found) => current && setEngine(found),
      // An unreachable host is reported by whatever the person tries next.
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [remote, worktreePath]);

  if (!remote || engine === null || engine.status.state === "ready")
    return null;
  const outdated = engine.status.state === "outdated";

  const install = async () => {
    setBusy(true);
    setError(null);
    useBrowserStore.setState({ engineProgress: null });
    try {
      setEngine(
        await unwrap(commands.browserHostEngineInstall(worktreePath, outdated)),
      );
      useBrowserRegistry.getState().clearError();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="absolute inset-0 z-30 flex items-center justify-center bg-background px-6 text-center">
      <div className="grid max-w-sm justify-items-center gap-2">
        <div role="status">
          <h2 className="text-ui font-semibold">
            {outdated
              ? text.hostOutdatedTitle(engine.host)
              : text.hostMissingTitle(engine.host)}
          </h2>
          <p className="mt-1 text-nested text-muted-foreground">
            {text.hostBody(engine.host)}
          </p>
        </div>
        {busy ? (
          <div className="mt-1 w-full text-left">
            <EngineProgressBar />
          </div>
        ) : (
          <Button type="button" size="sm" onClick={() => void install()}>
            {error !== null
              ? text.retry
              : outdated
                ? text.update
                : text.install}
          </Button>
        )}
        {error !== null && (
          <p
            role="alert"
            className="wrap-anywhere text-nested text-destructive"
          >
            {error}
          </p>
        )}
      </div>
    </div>
  );
}
