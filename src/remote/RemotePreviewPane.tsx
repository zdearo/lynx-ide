import { useEffect, useId, useRef, useState } from "react";
import {
  ArrowSquareOutIcon,
  BrowserIcon,
  LinkSimpleIcon,
} from "@phosphor-icons/react";
import { useShallow } from "zustand/react/shallow";

import { commands } from "@/bindings";
import { useBrowserStore } from "@/browser/browser-store";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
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
  checkoutId: string;
  port: number;
}

export function RemotePreviewPane({
  hostId,
  checkoutId,
  onBeforeOpen,
  onOpenPage,
}: {
  hostId: string;
  checkoutId: string | null;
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
      <div className="max-w-3xl space-y-4 p-4">
        <form
          className="space-y-2 rounded-lg border border-hairline bg-card p-3"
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
          <Label htmlFor={id}>{copy.port}</Label>
          <p id={`${id}-hint`} className="text-meta text-muted-foreground">
            {copy.portHint}
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <Input
              id={id}
              className="w-28"
              value={port}
              inputMode="numeric"
              required
              aria-invalid={invalid || undefined}
              aria-describedby={`${id}-hint`}
              placeholder={copy.portPlaceholder}
              onChange={(event) => {
                setInvalid(false);
                setPort(event.target.value);
              }}
            />
            <Button type="submit" size="sm">
              <LinkSimpleIcon aria-hidden="true" />
              {copy.forward}
            </Button>
          </div>
          {invalid && (
            <p role="alert" className="text-ui text-destructive">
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
        {ports.length === 0 && (
          <p className="text-ui text-muted-foreground">{copy.noPreviews}</p>
        )}
        <ul className="space-y-2">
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
    if (!ready || !checkoutId || opening) return;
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
        checkoutOf(remote, slot.hostId)?.id === checkoutId
      );
    };
    setError(undefined);
    setOpening(true);
    try {
      if (external) {
        await unwrapRemote(
          commands.remotePreviewOpenExternal(tunnelId, checkoutId),
        );
        return;
      }
      onBeforeOpen();
      const page = await unwrapRemote(
        commands.remotePreviewOpen(tunnelId, checkoutId),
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

  return (
    <li className="space-y-2 rounded-lg border border-hairline bg-card p-3">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h3 className="text-ui font-medium">{copy.remoteAddress(slot.port)}</h3>
        <span role="status" className="text-meta text-muted-foreground">
          {copy.previewPhase[slot.phase]}
        </span>
      </div>
      {ready && (
        <p className="font-mono text-nested text-muted-foreground">
          {ready.url}
        </p>
      )}
      {(slot.tunnel?.detail || slot.error || error) && (
        <RemoteProblem
          message={
            slot.error ?? error ?? slot.tunnel?.detail ?? copy.previewEnded
          }
        />
      )}
      <div className="flex flex-wrap gap-2">
        {ready && checkoutId && (
          <>
            <Button
              size="xs"
              disabled={opening}
              onClick={() => void open(false)}
            >
              <BrowserIcon aria-hidden="true" />
              {copy.openPreview}
            </Button>
            <Button
              size="xs"
              variant="outline"
              disabled={opening}
              onClick={() => void open(true)}
            >
              <ArrowSquareOutIcon aria-hidden="true" />
              {copy.external}
            </Button>
          </>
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
          <Button
            size="xs"
            variant="ghost"
            onClick={() =>
              void useRemoteStore.getState().stopPreview(slot.hostId, slot.port)
            }
          >
            {canRetry ? copy.dismissPreview : copy.stopPreview}
          </Button>
        )}
      </div>
    </li>
  );
}
