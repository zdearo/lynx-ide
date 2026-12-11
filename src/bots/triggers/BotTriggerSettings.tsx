import { useEffect, useRef, useState } from "react";
import {
  ArrowLeftIcon,
  FlashlightIcon,
  PlusIcon,
  TrashIcon,
} from "@phosphor-icons/react";

import type { BotTriggerView, TriggerRequest, TriggerView } from "@/bindings";
import { useBotCatalog } from "@/bots/connections/use-bot-catalog";
import { BotTriggerForm } from "@/bots/triggers/BotTriggerForm";
import { botTriggerApi } from "@/bots/triggers/trigger-api";
import {
  eventOptions,
  sourceName,
  type TriggerApi,
} from "@/bots/triggers/trigger-model";
import { DotsThreeIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { DialogDescription, DialogTitle } from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Switch } from "@/components/ui/switch";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { botTriggers as text } from "@/ui-copy/bot-triggers";

const hint = "text-meta leading-relaxed text-muted-foreground";
type Step =
  | { kind: "list" }
  | { kind: "edit"; row?: TriggerView }
  | { kind: "remove"; row: TriggerView };

export function BotTriggerSettings({
  botId,
  onBack,
  api = botTriggerApi,
}: {
  botId: string;
  onBack: () => void;
  api?: TriggerApi;
}) {
  const catalog = useBotCatalog(botId);
  const commentRepositories =
    catalog.view?.accounts
      .find(
        (account) => account.provider === "github" && account.officialGithub,
      )
      ?.grants.filter((grant) => grant.canComment)
      .map((grant) => grant.label) ?? [];
  const [step, setStep] = useState<Step>({ kind: "list" });
  const [view, setView] = useState<BotTriggerView>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [loadError, setLoadError] = useState(false);
  const live = useRef(false);
  const inflight = useRef(false);
  const heading = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    live.current = true;
    let current = true;
    void api(botId, { action: "list" }).then(
      (next) => {
        if (current) setView(next);
      },
      (error: unknown) => {
        if (!current) return;
        setLoadError(true);
        setProblem(errorMessage(error) || text.loadError);
      },
    );
    return () => {
      current = false;
      live.current = false;
    };
  }, [api, botId]);

  useEffect(() => {
    heading.current?.focus({ preventScroll: true });
  }, [step.kind]);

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

  function change(next: Step) {
    setProblem("");
    setStep(next);
  }

  const sources =
    view?.sources.filter((source) => eventOptions(source).length > 0) ?? [];
  const title =
    step.kind === "remove"
      ? text.confirmRemove
      : step.kind === "edit"
        ? step.row
          ? text.edit
          : text.create
        : text.title;

  return (
    <section
      className="flex min-h-0 flex-1 flex-col"
      data-bot-triggers-settings
    >
      <header className="flex shrink-0 items-start gap-2 border-b border-border px-4 py-3 pr-12">
        <TooltipIconButton
          label={
            step.kind === "list" ? text.backConfiguration : text.backTriggers
          }
          disabled={busy}
          className="-ml-1 shrink-0"
          onClick={() =>
            step.kind === "list" ? onBack() : change({ kind: "list" })
          }
        >
          <ArrowLeftIcon weight="bold" />
        </TooltipIconButton>
        <div className="grid min-w-0 gap-0.5">
          <DialogTitle ref={heading} tabIndex={-1} className="outline-none">
            {title}
          </DialogTitle>
          <DialogDescription className={hint}>
            {step.kind === "remove"
              ? text.removeHelp(step.row.config.name)
              : step.kind === "edit"
                ? step.row
                  ? text.editHelp
                  : text.newHelp
                : text.description}
          </DialogDescription>
        </div>
      </header>
      {step.kind === "remove" ? (
        <div className="flex min-h-0 flex-wrap items-center justify-end gap-2 px-4 py-4">
          {problem && (
            <p role="alert" className="mr-auto text-meta text-destructive">
              {problem}
            </p>
          )}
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
        </div>
      ) : step.kind === "edit" ? (
        <BotTriggerForm
          key={step.row?.id ?? "new"}
          botId={botId}
          initial={step.row}
          sources={sources}
          commentRepositories={commentRepositories}
          busy={busy}
          problem={problem}
          onCancel={() => change({ kind: "list" })}
          onSave={(config) =>
            void run({ action: "save", id: step.row?.id ?? null, config })
          }
        />
      ) : (
        <div className="min-h-0 flex-1 space-y-3 overflow-y-auto px-4 py-3">
          {problem && (
            <p role="alert" className="text-meta text-destructive">
              {problem}
            </p>
          )}
          {loadError ? (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => void run({ action: "list" })}
            >
              {text.retry}
            </Button>
          ) : !view ? (
            <p role="status" className={hint}>
              {text.loading}
            </p>
          ) : (
            <>
              {view.projectionCleanupPending && (
                <p role="status" className={hint}>
                  {text.projectionCleanupPending}
                </p>
              )}
              {view.triggers.length === 0 ? (
                <div className="grid justify-items-center gap-1.5 rounded-lg border border-dashed border-border px-4 py-6 text-center">
                  <FlashlightIcon
                    aria-hidden="true"
                    className="size-5 text-muted-foreground"
                  />
                  <h3 className="text-ui font-medium">{text.empty}</h3>
                  <p className={hint}>
                    {sources.length ? text.emptyHelp : text.sourceMissing}
                  </p>
                  {sources.length > 0 && (
                    <Button
                      size="sm"
                      className="mt-2"
                      disabled={busy}
                      onClick={() => change({ kind: "edit" })}
                    >
                      <PlusIcon aria-hidden="true" /> {text.create}
                    </Button>
                  )}
                </div>
              ) : (
                <>
                  <div className="flex items-center justify-between gap-2">
                    <p className={hint}>
                      {text.triggerCount(view.triggers.length)}
                    </p>
                    <Button
                      size="sm"
                      disabled={busy || !sources.length}
                      onClick={() => change({ kind: "edit" })}
                    >
                      <PlusIcon aria-hidden="true" /> {text.create}
                    </Button>
                  </div>
                  <ul
                    aria-label={text.title}
                    className="divide-y divide-border rounded-lg border border-border"
                  >
                    {view.triggers.map((row) => {
                      const source = sources.find(
                        (candidate) => candidate.id === row.config.sourceId,
                      );
                      const detail = [
                        sourceName(source),
                        ...row.config.events.map((event) => text.labels[event]),
                        (row.config.allowPublish ||
                          (source?.kind === "githubEvents" &&
                            commentRepositories.some(
                              (name) =>
                                name.toLowerCase() ===
                                source.label.toLowerCase(),
                            ) &&
                            row.config.events.some((event) =>
                              event.startsWith("github.pull_request."),
                            ))) &&
                          text.publishSummary,
                        row.config.checkProfile &&
                          text.checkProfileSummary(row.config.checkProfile),
                      ]
                        .filter(Boolean)
                        .join(" · ");
                      return (
                        <li
                          key={row.id}
                          className="flex min-w-0 items-center gap-2.5 px-2.5 py-2"
                        >
                          <button
                            type="button"
                            aria-label={text.editNamed(row.config.name)}
                            disabled={busy}
                            className="grid min-w-0 flex-1 gap-0.5 rounded-sm px-1 py-0.5 text-left outline-none hover:bg-muted/50 focus-visible:ring-2 focus-visible:ring-ring"
                            onClick={() => change({ kind: "edit", row })}
                          >
                            <span className="truncate text-ui font-medium">
                              {row.config.name}
                            </span>
                            <span
                              className="truncate text-meta text-muted-foreground"
                              title={detail}
                            >
                              {detail}
                            </span>
                          </button>
                          <span className="hidden shrink-0 items-center gap-1.5 text-meta text-muted-foreground sm:flex">
                            <span
                              aria-hidden="true"
                              className={cn(
                                "size-1.5 rounded-full",
                                row.enabled
                                  ? "bg-foreground/65"
                                  : "bg-muted-foreground/40",
                              )}
                            />
                            {row.enabled ? text.active : text.paused}
                          </span>
                          <Switch
                            size="sm"
                            className="mx-1.5"
                            checked={row.enabled}
                            aria-label={row.enabled ? text.pause : text.enable}
                            disabled={busy || (!row.enabled && !source?.active)}
                            onCheckedChange={(enabled) =>
                              void run({
                                action: "enable",
                                id: row.id,
                                enabled,
                              })
                            }
                          />
                          <DropdownMenu>
                            <DropdownMenuTrigger asChild>
                              <TooltipIconButton
                                size="icon-sm"
                                label={text.more}
                                disabled={busy}
                              >
                                <DotsThreeIcon />
                              </TooltipIconButton>
                            </DropdownMenuTrigger>
                            <DropdownMenuContent align="end">
                              <DropdownMenuItem
                                onSelect={() => change({ kind: "remove", row })}
                              >
                                <TrashIcon /> {text.remove}
                              </DropdownMenuItem>
                            </DropdownMenuContent>
                          </DropdownMenu>
                        </li>
                      );
                    })}
                  </ul>
                </>
              )}
              {view.triggers.length > 0 && sources.length === 0 && (
                <p className={hint}>{text.sourceMissing}</p>
              )}
              {sources.length > 0 &&
                sources.every((source) => !source.active) && (
                  <p className={hint}>{text.sourcesPaused}</p>
                )}
            </>
          )}
        </div>
      )}
    </section>
  );
}
