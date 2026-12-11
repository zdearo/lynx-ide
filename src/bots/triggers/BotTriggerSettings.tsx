import { useEffect, useRef, useState } from "react";
import { FlashlightIcon, PlusIcon } from "@phosphor-icons/react";

import type { BotTriggerView, TriggerRequest, TriggerView } from "@/bindings";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { BotTriggerForm } from "@/bots/triggers/BotTriggerForm";
import { botTriggerApi } from "@/bots/triggers/trigger-api";
import {
  eventOptions,
  sourceName,
  type TriggerApi,
} from "@/bots/triggers/trigger-model";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { errorMessage } from "@/lib/error-message";
import { botTriggers as text } from "@/ui-copy/bot-triggers";

const hint = "text-meta leading-relaxed text-muted-foreground";
type Step =
  | { kind: "list" }
  | { kind: "edit"; row?: TriggerView }
  | { kind: "remove"; row: TriggerView };

export function BotTriggerSettings({
  botId,
  api = botTriggerApi,
}: {
  botId: string;
  api?: TriggerApi;
}) {
  return <TriggerSettings key={botId} botId={botId} api={api} />;
}

function TriggerSettings({ botId, api }: { botId: string; api: TriggerApi }) {
  const [open, setOpen] = useState(false);
  const [step, setStep] = useState<Step>({ kind: "list" });
  const [view, setView] = useState<BotTriggerView>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [loadError, setLoadError] = useState(false);
  const live = useRef(false);
  const inflight = useRef(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLElement | null>(null);

  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  useEffect(() => {
    if (open) heading.current?.focus();
  }, [open, step.kind]);

  async function run(request: TriggerRequest) {
    if (inflight.current) return;
    inflight.current = true;
    setBusy(true);
    setProblem("");
    try {
      const next = await api(botId, request);
      if (!live.current) return;
      setView(next);
      setLoadError(false);
      if (request.action === "save" || request.action === "remove")
        setStep({ kind: "list" });
    } catch (error) {
      if (!live.current) return;
      if (request.action === "list") setLoadError(true);
      setProblem(
        errorMessage(error) ||
          (request.action === "list" ? text.loadError : text.saveError),
      );
    } finally {
      inflight.current = false;
      if (live.current) setBusy(false);
    }
  }

  function close() {
    if (inflight.current) return;
    setOpen(false);
  }

  function change(next: Step) {
    setProblem("");
    setStep(next);
  }

  const sources =
    view?.sources.filter((source) => eventOptions(source).length > 0) ?? [];
  return (
    <>
      <BotConfigRow
        label={text.title}
        summary={text.summary}
        onClick={() => {
          opener.current =
            document.activeElement instanceof HTMLElement
              ? document.activeElement
              : null;
          change({ kind: "list" });
          setOpen(true);
          void run({ action: "list" });
        }}
      />
      <Dialog
        open={open}
        onOpenChange={(next) => {
          if (!next) close();
        }}
      >
        <DialogContent
          className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-lg"
          data-bot-triggers-settings
          onCloseAutoFocus={(event) => {
            if (!opener.current?.isConnected) return;
            event.preventDefault();
            opener.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle ref={heading} tabIndex={-1} className="outline-none">
              {step.kind === "remove"
                ? text.confirmRemove
                : step.kind === "edit"
                  ? step.row
                    ? text.edit
                    : text.create
                  : text.title}
            </DialogTitle>
            <DialogDescription>
              {step.kind === "remove"
                ? text.removeHelp(step.row.config.name)
                : step.kind === "edit"
                  ? step.row
                    ? text.editHelp
                    : text.newHelp
                  : text.description}
            </DialogDescription>
          </DialogHeader>
          {problem && (
            <p role="alert" className="text-meta text-destructive">
              {problem}
            </p>
          )}
          {step.kind === "remove" ? (
            <DialogFooter>
              <Button
                variant="outline"
                disabled={busy}
                onClick={() => change({ kind: "list" })}
              >
                {text.cancel}
              </Button>
              <Button
                variant="destructive"
                disabled={busy}
                onClick={() => void run({ action: "remove", id: step.row.id })}
              >
                {text.remove}
              </Button>
            </DialogFooter>
          ) : step.kind === "edit" ? (
            <BotTriggerForm
              key={step.row?.id ?? "new"}
              botId={botId}
              initial={step.row}
              sources={sources}
              busy={busy}
              onCancel={() => change({ kind: "list" })}
              onSave={(config) =>
                void run({ action: "save", id: step.row?.id ?? null, config })
              }
            />
          ) : (
            <>
              {loadError ? (
                <Button
                  size="sm"
                  variant="outline"
                  disabled={busy}
                  className="w-fit"
                  onClick={() => void run({ action: "list" })}
                >
                  {text.retry}
                </Button>
              ) : !view ? (
                <p role="status" className={hint}>
                  {text.loading}
                </p>
              ) : (
                <div className="grid min-w-0 gap-3">
                  {view.triggers.length === 0 ? (
                    <div className="grid justify-items-center gap-1.5 rounded-lg border border-dashed border-sidebar-border p-4 text-center">
                      <FlashlightIcon
                        aria-hidden="true"
                        className="size-5 text-muted-foreground"
                      />
                      <h3 className="text-ui font-medium">{text.empty}</h3>
                      <p className={hint}>
                        {sources.length ? text.emptyHelp : text.sourceMissing}
                      </p>
                    </div>
                  ) : (
                    <ul
                      aria-label={text.title}
                      className="divide-y divide-sidebar-border rounded-md border border-sidebar-border"
                    >
                      {view.triggers.map((row) => {
                        const source = sources.find(
                          (candidate) => candidate.id === row.config.sourceId,
                        );
                        return (
                          <li key={row.id} className="grid min-w-0 gap-2 p-2.5">
                            <div className="flex min-w-0 items-baseline justify-between gap-2">
                              <span className="break-words text-ui font-medium">
                                {row.config.name}
                              </span>
                              <span className="shrink-0 text-meta text-muted-foreground">
                                {row.enabled ? text.active : text.paused}
                              </span>
                            </div>
                            <p className={hint}>{sourceName(source)}</p>
                            <p className={hint}>
                              {row.config.events
                                .map((event) => text.labels[event])
                                .join(" · ")}
                            </p>
                            {(row.config.allowPublish ||
                              row.config.checkProfile) && (
                              <p className={hint}>
                                {[
                                  row.config.allowPublish
                                    ? text.publishSummary
                                    : null,
                                  row.config.checkProfile
                                    ? text.checkProfileSummary(
                                        row.config.checkProfile,
                                      )
                                    : null,
                                ]
                                  .filter(Boolean)
                                  .join(" · ")}
                              </p>
                            )}
                            <div className="flex flex-wrap gap-1.5">
                              <Button
                                size="xs"
                                variant="outline"
                                disabled={busy}
                                onClick={() => change({ kind: "edit", row })}
                              >
                                {text.edit}
                              </Button>
                              <Button
                                size="xs"
                                variant="outline"
                                disabled={
                                  busy || (!row.enabled && !source?.active)
                                }
                                onClick={() =>
                                  void run({
                                    action: "enable",
                                    id: row.id,
                                    enabled: !row.enabled,
                                  })
                                }
                              >
                                {row.enabled ? text.pause : text.enable}
                              </Button>
                              <Button
                                size="xs"
                                variant="ghost"
                                disabled={busy}
                                onClick={() => change({ kind: "remove", row })}
                              >
                                {text.remove}
                              </Button>
                            </div>
                          </li>
                        );
                      })}
                    </ul>
                  )}
                  {view.triggers.length > 0 && sources.length === 0 && (
                    <p className={hint}>{text.sourceMissing}</p>
                  )}
                  {sources.length > 0 &&
                    sources.every((source) => !source.active) && (
                      <p className={hint}>{text.sourcesPaused}</p>
                    )}
                  <Button
                    size="sm"
                    className="w-fit"
                    disabled={busy || !sources.length}
                    onClick={() => change({ kind: "edit" })}
                  >
                    <PlusIcon aria-hidden="true" /> {text.create}
                  </Button>
                </div>
              )}
              <DialogFooter>
                <Button variant="outline" disabled={busy} onClick={close}>
                  {text.done}
                </Button>
              </DialogFooter>
            </>
          )}
        </DialogContent>
      </Dialog>
    </>
  );
}
