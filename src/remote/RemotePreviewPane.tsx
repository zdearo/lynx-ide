import { useEffect, useId, useRef, useState } from "react";
import {
  ArrowSquareOutIcon,
  BrowserIcon,
  CaretDownIcon,
  DotsThreeIcon,
  LinkSimpleIcon,
  XIcon,
} from "@phosphor-icons/react";
import { useShallow } from "zustand/react/shallow";

import { commands } from "@/bindings";
import { EngineProgressBar } from "@/browser/EngineProgressBar";
import { useBrowserStore } from "@/browser/browser-store";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { errorMessage } from "@/lib/error-message";
import { IpcRequestError, unwrap } from "@/lib/ipc-result";
import { cn } from "@/lib/utils";
import { unwrapRemote } from "@/remote/remote-result";
import { RemoteProblem } from "@/remote/RemoteForms";
import { useRemoteStore } from "@/remote/remote-ipc";
import {
  checkoutOf,
  previewKey,
  type PreviewSlot,
} from "@/remote/remote-store";
import { browserCopy } from "@/ui-copy/browser";
import { remoteCopy as copy } from "@/ui-copy/remote";

export interface PreviewPage {
  pageId: number;
  tunnelId: string;
  hostId: string;
  checkoutId: string | null;
  port: number;
}

export function RemotePreviewPane({
  hostId,
  checkoutId = null,
  onBeforeOpen,
  onOpenPage,
}: {
  hostId: string;
  checkoutId?: string | null;
  onBeforeOpen: () => void;
  onOpenPage: (page: PreviewPage) => void;
}) {
  const id = useId();
  const [port, setPort] = useState("");
  const [invalid, setInvalid] = useState(false);
  const ports = useRemoteStore(
    useShallow((s) =>
      Object.values(s.previews).filter(
        (slot): slot is PreviewSlot => slot?.hostId === hostId,
      ),
    ),
  );
  const pollingError = useRemoteStore((s) => s.previewsError);

  return (
    <section className="min-w-0 space-y-4 p-3 sm:p-4">
      <form
        className="space-y-2"
        onSubmit={(event) => {
          event.preventDefault();
          const number = Number(port);
          if (
            !/^\d+$/.test(port) ||
            !Number.isInteger(number) ||
            number < 1 ||
            number > 65535
          ) {
            setInvalid(true);
            return;
          }
          setInvalid(false);
          void useRemoteStore.getState().startPreview(hostId, number);
          setPort("");
        }}
      >
        <div className="flex flex-wrap items-end justify-between gap-x-4 gap-y-2">
          <div className="space-y-0.5">
            <Label htmlFor={id}>{copy.port}</Label>
            <p id={`${id}-hint`} className="text-meta text-muted-foreground">
              {copy.portHint}
            </p>
          </div>
          <div className="flex items-center gap-2">
            <Input
              id={id}
              className="h-8 w-24"
              value={port}
              inputMode="numeric"
              required
              aria-invalid={invalid || undefined}
              aria-describedby={
                invalid ? `${id}-hint ${id}-invalid` : `${id}-hint`
              }
              placeholder={copy.portPlaceholder}
              onChange={(event) => {
                setInvalid(false);
                setPort(event.target.value);
              }}
            />
            <Button type="submit" size="sm" variant="outline">
              <LinkSimpleIcon aria-hidden="true" />
              {copy.forward}
            </Button>
          </div>
        </div>
        {invalid && (
          <p
            id={`${id}-invalid`}
            role="alert"
            className="text-ui text-destructive"
          >
            {copy.invalidPort}
          </p>
        )}
      </form>
      {pollingError && (
        <RemoteProblem message={pollingError}>
          <Button
            variant="outline"
            size="xs"
            onClick={() => void useRemoteStore.getState().refreshPreviews()}
          >
            {copy.retry}
          </Button>
        </RemoteProblem>
      )}
      {ports.length === 0 ? (
        <p className="rounded-lg border border-dashed border-hairline px-3 py-4 text-ui text-muted-foreground">
          {copy.noPreviews}
        </p>
      ) : (
        <ul className="divide-y divide-hairline rounded-lg border border-hairline bg-card">
          {ports.map((slot) => (
            <PreviewRow
              key={slot.tunnel?.id ?? previewKey(slot.hostId, slot.port)}
              slot={slot}
              checkoutId={checkoutId}
              onBeforeOpen={onBeforeOpen}
              onOpenPage={onOpenPage}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

function PreviewRow({
  slot,
  checkoutId,
  onBeforeOpen,
  onOpenPage,
}: {
  slot: PreviewSlot;
  checkoutId: string | null;
  onBeforeOpen: () => void;
  onOpenPage: (page: PreviewPage) => void;
}) {
  const [error, setError] = useState<string>();
  const [engineNeeded, setEngineNeeded] = useState<EngineNeeded>();
  const [opening, setOpening] = useState(false);
  const inFlight = useRef(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const ready = slot.phase === "ready" && slot.tunnel;
  const canRemove = slot.phase !== "stopping";
  const canRetry = slot.phase === "disconnected" || slot.phase === "failed";

  const isCurrent = (tunnelId: string) => {
    const remote = useRemoteStore.getState();
    const current = remote.previews[previewKey(slot.hostId, slot.port)];
    return (
      mounted.current &&
      remote.hostId === slot.hostId &&
      current?.phase === "ready" &&
      current.tunnel?.id === tunnelId &&
      (checkoutId === null ||
        checkoutOf(remote, slot.hostId)?.id === checkoutId)
    );
  };

  const open = async (destination: "internal" | "external") => {
    if (!ready || inFlight.current || !isCurrent(ready.id)) return;
    const tunnelId = ready.id;
    inFlight.current = true;
    setOpening(true);
    setError(undefined);
    try {
      if (destination === "external") {
        await unwrapRemote(
          checkoutId === null
            ? commands.remoteHostPreviewOpenExternal(tunnelId, slot.hostId)
            : commands.remotePreviewOpenExternal(tunnelId, checkoutId),
        );
        return;
      }
      const page = await unwrapRemote(
        checkoutId === null
          ? commands.remoteHostPreviewOpen(tunnelId, slot.hostId)
          : commands.remotePreviewOpen(tunnelId, checkoutId),
      );
      if (!isCurrent(tunnelId)) return;
      onBeforeOpen();
      const state = await unwrap(commands.browserPageShow(page.id));
      if (!isCurrent(tunnelId)) return;
      useBrowserStore.getState().apply(state);
      onOpenPage({
        pageId: page.id,
        tunnelId,
        hostId: slot.hostId,
        checkoutId,
        port: slot.port,
      });
    } catch (failure) {
      if (!isCurrent(tunnelId)) return;
      const issue =
        destination === "internal"
          ? await previewEngineIssue(failure)
          : undefined;
      if (!isCurrent(tunnelId)) return;
      if (issue) {
        setEngineNeeded(issue);
      } else {
        if (destination === "internal") setEngineNeeded(undefined);
        setError(errorMessage(failure));
      }
    } finally {
      inFlight.current = false;
      if (mounted.current) setOpening(false);
    }
  };

  const install = async () => {
    if (!ready || !engineNeeded || !isCurrent(ready.id)) return;
    const browser = useBrowserStore.getState();
    if (browser.engineBusy) return;
    setError(undefined);
    await browser.installEngine(engineNeeded === "outdated");
    if (!isCurrent(ready.id)) return;
    const { engine, engineError } = useBrowserStore.getState();
    if (engine?.state === "ready" && !engineError) setEngineNeeded(undefined);
  };

  const dismiss = () =>
    void useRemoteStore.getState().stopPreview(slot.hostId, slot.port);
  const warning = slot.error ?? error ?? slot.tunnel?.detail;

  return (
    <li className="min-w-0 px-3 py-2.5">
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <div className="min-w-0 space-y-0.5">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
            <h3 className="text-ui font-medium">
              {copy.remoteAddress(slot.port)}
            </h3>
            <span
              role="status"
              className={cn(
                "inline-flex items-center gap-1.5 whitespace-nowrap text-meta text-muted-foreground",
                canRetry && "text-destructive",
              )}
            >
              <span
                aria-hidden="true"
                className={cn(
                  "size-1.5 rounded-full bg-current",
                  ready && "bg-live",
                )}
              />
              {copy.previewPhase[slot.phase]}
            </span>
          </div>
          {ready && (
            <p className="wrap-anywhere font-mono text-nested text-muted-foreground">
              {ready.url}
            </p>
          )}
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-1">
          {ready && (
            <PreviewOpenButton
              port={slot.port}
              opening={opening}
              openInternal={() => void open("internal")}
              openExternal={() => void open("external")}
            />
          )}
          {canRetry && (
            <Button
              size="xs"
              variant="outline"
              onClick={() =>
                void useRemoteStore
                  .getState()
                  .startPreview(slot.hostId, slot.port)
              }
            >
              {copy.retryPreview}
            </Button>
          )}
          {canRemove && (
            <DropdownMenu modal={false}>
              <DropdownMenuTrigger asChild>
                <TooltipIconButton
                  label={copy.previewActions(slot.port)}
                  size="icon-xs"
                >
                  <DotsThreeIcon aria-hidden="true" weight="bold" />
                </TooltipIconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" className="w-44">
                <DropdownMenuItem onSelect={dismiss}>
                  <XIcon aria-hidden="true" />
                  {canRetry ? copy.dismissPreview : copy.stopPreview}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          )}
        </div>
      </div>
      {ready && engineNeeded && (
        <PreviewEngineNotice
          needed={engineNeeded}
          onInstall={() => void install()}
        />
      )}
      {warning && (
        <p
          role="alert"
          className="mt-1.5 wrap-anywhere text-meta text-destructive"
        >
          {warning}
        </p>
      )}
    </li>
  );
}

function PreviewOpenButton({
  port,
  opening,
  openInternal,
  openExternal,
}: {
  port: number;
  opening: boolean;
  openInternal: () => void;
  openExternal: () => void;
}) {
  const installing = useBrowserStore((s) => s.engineBusy);
  return (
    <div className="inline-flex items-center">
      <Button
        type="button"
        size="xs"
        className="rounded-r-none focus-visible:z-10"
        disabled={opening || installing}
        onClick={openInternal}
      >
        <BrowserIcon aria-hidden="true" />
        {copy.openPreview}
      </Button>
      <DropdownMenu modal={false}>
        <DropdownMenuTrigger asChild>
          <TooltipIconButton
            label={copy.previewOpenOptions(port)}
            variant="default"
            className="rounded-l-none border-l-primary-foreground/25 focus-visible:z-10"
            disabled={opening}
          >
            <CaretDownIcon aria-hidden="true" />
          </TooltipIconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-44">
          <DropdownMenuItem onSelect={openExternal}>
            <ArrowSquareOutIcon aria-hidden="true" />
            {copy.external}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

type EngineNeeded = "missing" | "outdated";

async function previewEngineIssue(
  failure: unknown,
): Promise<EngineNeeded | undefined> {
  if (failure instanceof IpcRequestError) {
    if (failure.kind === "browserEngineMissing") return "missing";
    if (failure.kind === "browserEngineOutdated") return "outdated";
  }
  // Remote preview creation returns a string error. Ask the actual engine
  // status instead of inferring installation state from English error text.
  try {
    const { state } = await unwrap(commands.browserEngineStatus());
    if (state === "missing" || state === "outdated") return state;
  } catch {
    // Keep the preview's original error if engine status is unavailable.
  }
  return undefined;
}

function PreviewEngineNotice({
  needed,
  onInstall,
}: {
  needed: EngineNeeded;
  onInstall: () => void;
}) {
  const busy = useBrowserStore((s) => s.engineBusy);
  const error = useBrowserStore((s) => s.engineError);
  const text = browserCopy.browser.engine;
  const title = needed === "outdated" ? text.outdatedTitle : text.missingTitle;
  return (
    <div className="mt-2 space-y-1.5 rounded-md border border-hairline bg-background p-2.5">
      <div role="status">
        <p className="text-ui font-medium">{title}</p>
        <p className="text-meta text-muted-foreground">
          {needed === "outdated" ? text.outdatedBody : text.missingBody}
        </p>
      </div>
      {busy ? (
        <EngineProgressBar />
      ) : (
        <Button type="button" size="xs" variant="outline" onClick={onInstall}>
          {error
            ? text.retry
            : needed === "outdated"
              ? text.update
              : text.install}
        </Button>
      )}
      {error && (
        <p role="alert" className="wrap-anywhere text-meta text-destructive">
          {error}
        </p>
      )}
    </div>
  );
}
