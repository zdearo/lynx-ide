import { useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import {
  CheckCircleIcon,
  CircleIcon,
  SpinnerIcon,
} from "@phosphor-icons/react";

import { commands, type HostSetupReport } from "@/bindings";
import { Button } from "@/components/ui/button";
import { DialogFooter } from "@/components/ui/dialog";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import {
  canInstallHostPackages,
  hostSetupManualCommand,
  hostSetupPackages,
  isHostReady,
  missingHostPackages,
} from "@/remote/host-setup";
import {
  attachRemoteShell,
  connectRemoteSetupShell,
  forgetRemoteShell,
  remoteSetupShellId,
} from "@/remote/remote-terminal";
import { unwrapRemote } from "@/remote/remote-result";
import { remoteCopy as copy } from "@/ui-copy/remote";

export function RemoteHostSetup({
  alias,
  onBack,
  onReady,
  onBusyChange,
  finishLabel,
}: {
  alias: string;
  onBack?: () => void;
  onReady: () => Promise<void>;
  onBusyChange: (busy: boolean) => void;
  finishLabel: string;
}) {
  const [phase, setPhase] = useState<
    "checking" | "installing" | "saving" | "idle"
  >("checking");
  const [report, setReport] = useState<HostSetupReport>();
  const [error, setError] = useState<string>();
  const [copied, setCopied] = useState(false);
  const [interactive, setInteractive] = useState(false);
  const [installMessage, setInstallMessage] = useState<string>();
  const interactiveSlot = useRef<HTMLDivElement | null>(null);
  const stopInteractive = useRef<(() => void) | undefined>(undefined);
  const current = useRef(true);
  const busy = phase !== "idle";
  const ready = !error && report && isHostReady(report);
  const packages = report ? missingHostPackages(report) : [];
  const canInstall =
    report && packages.length > 0 && canInstallHostPackages(report);
  const manual = report && hostSetupManualCommand(report);
  const needsSudo = report?.privilege === "sudoPrompt";
  const unavailable =
    report && hostSetupPackages.some((tool) => report[tool] === "unavailable");

  useEffect(() => {
    current.current = true;
    let waiting = true;
    void unwrapRemote(commands.remoteHostSetupCheck(alias))
      .then(
        (value) => {
          if (waiting) setReport(value);
        },
        (failure: unknown) => {
          if (waiting) setError(errorMessage(failure));
        },
      )
      .finally(() => {
        if (waiting) setPhase("idle");
      });
    return () => {
      waiting = false;
      current.current = false;
      stopInteractive.current?.();
    };
  }, [alias]);

  async function advance(next: "checking" | "installing" | "saving") {
    if (busy) return;
    setError(undefined);
    setCopied(false);
    setInstallMessage(undefined);
    if (next !== "checking") onBusyChange(true);
    const useSudoTerminal = next === "installing" && needsSudo;

    try {
      if (useSudoTerminal) {
        // Make the host prompt visible before xterm measures its PTY.
        flushSync(() => {
          setPhase(next);
          setInteractive(true);
        });
        const setupId = remoteSetupShellId(alias);
        let detach: (() => void) | undefined;
        const completed = await new Promise<boolean | "closed">((resolve) => {
          stopInteractive.current = () => resolve("closed");
          const slot = interactiveSlot.current;
          if (!slot) {
            resolve(false);
            return;
          }
          void connectRemoteSetupShell(alias, packages, slot, resolve).then(
            (opened) => {
              if (!opened) resolve(false);
              else if (stopInteractive.current)
                detach = attachRemoteShell(setupId, slot);
            },
            () => resolve(false),
          );
        });
        stopInteractive.current = undefined;
        detach?.();
        forgetRemoteShell(setupId);
        if (!current.current) return;
        setInteractive(false);
        if (completed === "closed") {
          setInstallMessage(copy.setup.stoppedInstaller);
          return;
        }
        // The installer exiting (even with 0) never marks a host ready.
        setPhase("checking");
        const checked = await unwrapRemote(
          commands.remoteHostSetupCheck(alias),
        );
        if (!current.current) return;
        setReport(checked);
        if (!isHostReady(checked)) setInstallMessage(copy.setup.installFailed);
        return;
      }
      setPhase(next);
      if (next === "saving") {
        await onReady();
        return;
      }
      const value = await unwrapRemote(
        next === "installing"
          ? commands.remoteHostSetupInstall(alias, packages)
          : commands.remoteHostSetupCheck(alias),
      );
      if (current.current) setReport(value);
    } catch (failure) {
      if (current.current) setError(errorMessage(failure));
    } finally {
      if (current.current) setPhase("idle");
      // Saving can unmount this step before finally runs, but the parent dialog
      // must release its lock so the next host can be added.
      if (next !== "checking") onBusyChange(false);
    }
  }

  const installIssue =
    installMessage ??
    (report?.result === "installFailed" ? copy.setup.installFailed : undefined);
  const headline =
    phase === "installing"
      ? copy.setup.installing
      : phase === "checking"
        ? copy.setup.checking
        : ready
          ? copy.setup.ready
          : report
            ? copy.setup.incomplete
            : copy.setup.checkFailed;

  return (
    <>
      <div className="grid gap-3" aria-busy={busy}>
        <div
          role="status"
          className="flex min-w-0 items-center gap-2 rounded-md border border-hairline bg-muted/40 px-3 py-2 text-ui font-medium"
        >
          {busy ? (
            <SpinnerIcon
              className="size-4 shrink-0 motion-safe:animate-spin"
              aria-hidden="true"
            />
          ) : ready ? (
            <CheckCircleIcon
              weight="fill"
              className="size-4 shrink-0 text-live"
              aria-hidden="true"
            />
          ) : (
            <CircleIcon
              className="size-4 shrink-0 text-muted-foreground"
              aria-hidden="true"
            />
          )}
          {headline}
        </div>
        {interactive && (
          <div className="grid min-w-0 gap-2">
            <p className="text-meta text-muted-foreground">
              {copy.setup.sudoPrompt}
            </p>
            <div
              ref={interactiveSlot}
              role="region"
              aria-label={copy.setup.installWithSudo}
              className="h-36 min-w-0 overflow-hidden rounded-md border border-hairline bg-background p-2"
            />
          </div>
        )}
        {report && !interactive && (
          <dl className="divide-y divide-hairline rounded-md border border-hairline px-3">
            {report.manager && (
              <div className="flex items-center justify-between gap-2 py-2 text-ui">
                <dt className="font-medium">{copy.setup.packageManager}</dt>
                <dd className="text-meta text-muted-foreground">
                  {copy.setup.manager[report.manager]}
                </dd>
              </div>
            )}
            {hostSetupPackages.map((tool) => (
              <div
                key={tool}
                className="flex items-center justify-between gap-2 py-2 text-ui"
              >
                <dt className="font-medium">{copy.setup.tools[tool]}</dt>
                <dd
                  className={cn(
                    "text-meta",
                    report[tool] === "ready"
                      ? "text-live"
                      : "text-muted-foreground",
                  )}
                >
                  {copy.setup.requirement[report[tool]]}
                </dd>
              </div>
            ))}
          </dl>
        )}
        {unavailable && !busy && (
          <p className="text-meta text-muted-foreground">
            {report?.tmux === "unavailable"
              ? copy.setup.tmuxUnavailable
              : copy.setup.toolUnavailable}
          </p>
        )}
        {installIssue && !busy && (
          <p role="alert" className="text-meta text-destructive">
            {installIssue}
          </p>
        )}
        {error && !busy && (
          <p role="alert" className="break-words text-ui text-destructive">
            {error}
          </p>
        )}
        {canInstall && !busy && !installIssue && (
          <p className="text-meta text-muted-foreground">
            {needsSudo ? copy.setup.sudoHint : copy.setup.installHint}
          </p>
        )}
        {report?.manager === "pacman" && installIssue && !busy && (
          <p className="text-meta text-muted-foreground">
            {copy.setup.pacmanHint}
          </p>
        )}
        {packages.length > 0 && !busy && (!canInstall || !!installIssue) && (
          <div className="grid gap-2">
            <p className="text-meta text-muted-foreground">
              {manual ? copy.setup.manualCommand : copy.setup.manualOther}
            </p>
            {manual && (
              <div className="flex min-w-0 flex-wrap items-start gap-2 rounded-md border border-hairline bg-muted/40 p-2">
                <code className="min-w-0 flex-1 break-words text-meta">
                  {manual}
                </code>
                <Button
                  type="button"
                  size="xs"
                  variant="ghost"
                  onClick={() => {
                    void navigator.clipboard.writeText(manual).then(
                      () => setCopied(true),
                      () => setError(copy.setup.copyFailed),
                    );
                  }}
                >
                  {copied ? copy.copied : copy.setup.copyCommand}
                </Button>
              </div>
            )}
          </div>
        )}
      </div>
      {interactive ? (
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            onClick={() => stopInteractive.current?.()}
          >
            {copy.setup.stopInstaller}
          </Button>
        </DialogFooter>
      ) : (
        <DialogFooter>
          {onBack && (
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={onBack}
            >
              {copy.setup.back}
            </Button>
          )}
          {!ready && (
            <Button
              type="button"
              variant={canInstall ? "outline" : "default"}
              disabled={busy}
              onClick={() => void advance("checking")}
            >
              {copy.setup.checkAgain}
            </Button>
          )}
          {!ready && canInstall && (
            <Button
              type="button"
              disabled={busy || !!error}
              onClick={() => void advance("installing")}
            >
              {needsSudo ? copy.setup.installWithSudo : copy.setup.install}
            </Button>
          )}
          {ready && (
            <Button
              type="button"
              disabled={busy}
              onClick={() => void advance("saving")}
            >
              {phase === "saving" ? copy.saving : finishLabel}
            </Button>
          )}
        </DialogFooter>
      )}
    </>
  );
}
