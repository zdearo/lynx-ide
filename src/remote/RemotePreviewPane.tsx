import { useEffect, useId, useRef, useState } from "react";
import {
  ArrowSquareOutIcon,
  BrowserIcon,
  DotsThreeIcon,
  LinkSimpleIcon,
  XIcon,
} from "@phosphor-icons/react";
import { useShallow } from "zustand/react/shallow";

import { commands } from "@/bindings";
import { useBrowserStore } from "@/browser/browser-store";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { cn } from "@/lib/utils";
import { unwrapRemote } from "@/remote/remote-result";
import { RemoteProblem } from "@/remote/RemoteForms";
import { useRemoteStore } from "@/remote/remote-ipc";
import {
  checkoutOf,
  previewKey,
  type PreviewSlot,
} from "@/remote/remote-store";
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
    <section className="min-h-0 flex-1 overflow-auto">
      <div className="max-w-4xl space-y-4 p-3 sm:p-4">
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
                key={slot.port}
                slot={slot}
                checkoutId={checkoutId}
                onBeforeOpen={onBeforeOpen}
                onOpenPage={onOpenPage}
              />
            ))}
          </ul>
        )}
      </div>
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
  const [opening, setOpening] = useState(false);
  const request = useRef(0);
  useEffect(
    () => () => {
      request.current += 1;
    },
    [],
  );
  const ready = slot.phase === "ready" && slot.tunnel;
  const canRemove = slot.phase !== "stopping";
  const canRetry = slot.phase === "disconnected" || slot.phase === "failed";

  const open = async (external: boolean) => {
    if (!ready || opening) return;
    const tunnelId = ready.id;
    const key = previewKey(slot.hostId, slot.port);
    const started = ++request.current;
    const isCurrent = () => {
      const remote = useRemoteStore.getState();
      const current = remote.previews[key];
      return (
        request.current === started &&
        remote.hostId === slot.hostId &&
        current?.phase === "ready" &&
        current.tunnel?.id === tunnelId &&
        (checkoutId === null ||
          checkoutOf(remote, slot.hostId)?.id === checkoutId)
      );
    };
    setError(undefined);
    setOpening(true);
    try {
      if (external) {
        await unwrapRemote(
          checkoutId === null
            ? commands.remoteHostPreviewOpenExternal(tunnelId, slot.hostId)
            : commands.remotePreviewOpenExternal(tunnelId, checkoutId),
        );
        return;
      }
      onBeforeOpen();
      const page = await unwrapRemote(
        checkoutId === null
          ? commands.remoteHostPreviewOpen(tunnelId, slot.hostId)
          : commands.remotePreviewOpen(tunnelId, checkoutId),
      );
      if (!isCurrent()) return;
      const state = await unwrap(commands.browserPageShow(page.id));
      if (!isCurrent()) return;
      useBrowserStore.getState().apply(state);
      onOpenPage({
        pageId: page.id,
        tunnelId,
        hostId: slot.hostId,
        checkoutId,
        port: slot.port,
      });
    } catch (failure) {
      if (isCurrent()) setError(errorMessage(failure));
    } finally {
      if (request.current === started) setOpening(false);
    }
  };

  const dismiss = () =>
    void useRemoteStore.getState().stopPreview(slot.hostId, slot.port);
  const warning = slot.error ?? error ?? slot.tunnel?.detail;

  return (
    <li className="px-3 py-2.5">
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
            <p className="font-mono text-nested text-muted-foreground">
              {ready.url}
            </p>
          )}
        </div>
        <div className="ml-auto flex items-center gap-1">
          {ready && (
            <Button
              size="xs"
              disabled={opening}
              onClick={() => void open(false)}
            >
              <BrowserIcon aria-hidden="true" />
              {copy.openPreview}
            </Button>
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
                {ready && (
                  <>
                    <DropdownMenuItem
                      disabled={opening}
                      onSelect={() => void open(true)}
                    >
                      <ArrowSquareOutIcon aria-hidden="true" />
                      {copy.external}
                    </DropdownMenuItem>
                    <DropdownMenuSeparator />
                  </>
                )}
                <DropdownMenuItem onSelect={dismiss}>
                  <XIcon aria-hidden="true" />
                  {canRetry ? copy.dismissPreview : copy.stopPreview}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          )}
        </div>
      </div>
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
