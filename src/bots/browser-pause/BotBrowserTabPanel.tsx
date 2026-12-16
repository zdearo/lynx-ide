import { useCallback, useEffect, useId, useRef, useState } from "react";
import { BrowsersIcon } from "@phosphor-icons/react";

import {
  commands,
  events,
  type BotTabChoice,
  type BotTabView,
  type Stage,
} from "@/bindings";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { botThread } from "@/bots/bot-chat-store";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

const text = copy.browser.botPause;

function isFinal(stage: Stage | null): boolean {
  return stage === "resumed" || stage === "discarded";
}

function needsNewTab(stage: Stage | null): boolean {
  return stage === "tabClosed" || stage === "restarted";
}

function canDiscard(stage: Stage | null): boolean {
  return stage !== null && !isFinal(stage);
}

function statusSummary(view: BotTabView): string {
  const host = view.host;
  switch (view.stage) {
    case "paused":
      return host ? text.pausedSummary(host) : text.pausedShort;
    case "returned":
      return host ? text.returnedSummary(host) : text.returnedShort;
    case "tabClosed":
      return text.tabClosedShort;
    case "restarted":
      return text.restartedShort;
    case "controlLost":
      return text.controlLostShort;
    case "resumed":
      return text.resumedShort;
    case "discarded":
      return text.discardedShort;
    default:
      if (view.unknown.length > 0)
        return text.unknownCount(view.unknown.length);
      if (view.tab !== null) return text.tabReadyShort;
      if (view.candidates.length > 0)
        return text.candidatesCount(view.candidates.length);
      return text.tabReadyShort;
  }
}

function stageDescription(view: BotTabView): string {
  switch (view.stage) {
    case "paused":
      return text.paused;
    case "returned":
      return text.returned;
    case "tabClosed":
      return text.tabClosed;
    case "restarted":
      return text.restarted;
    case "controlLost":
      return text.controlLost;
    case "resumed":
      return text.resumed;
    case "discarded":
      return text.discarded;
    default:
      if (view.tab !== null) return text.tabReady;
      if (view.candidates.length > 0) return text.candidatesHint;
      return text.tabReady;
  }
}

function hasContext(view: BotTabView | null): boolean {
  return (
    view !== null &&
    (view.tab !== null ||
      view.stage !== null ||
      view.unknown.length > 0 ||
      view.candidates.length > 0)
  );
}

function documentHidden(): boolean {
  return (
    typeof document !== "undefined" &&
    (document.hidden || document.visibilityState === "hidden")
  );
}

/**
 * The bot's browser tab for the active conversation thread: its pause state, the bot's free tabs and the
 * actions the person alone may take. It never resumes, sends a message or repeats an unknown action on its
 * own. It reads on mount, when visible again, when actions open, after an action and, coalesced per tick,
 * when a control, tab, registry, page or conversation event changes the thread's context.
 */
export function BotBrowserTabPanel({
  bot,
  thread,
}: {
  bot: string;
  thread: string;
}) {
  const generatedId = useId();
  const panelId = `bot-browser-tab-${generatedId.replace(/[^a-zA-Z0-9_-]/g, "")}`;
  const [view, setView] = useState<BotTabView | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [success, setSuccess] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [busy, setBusy] = useState(false);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const [selectedCandidate, setSelectedCandidate] = useState<number | null>(
    null,
  );
  const viewSeq = useRef(0);
  const actionSeq = useRef(0);
  const busyRef = useRef(false);
  const refreshTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const clearRefreshTimer = useCallback(() => {
    if (refreshTimer.current !== null) {
      clearTimeout(refreshTimer.current);
      refreshTimer.current = null;
    }
  }, []);

  const loadView = useCallback(async () => {
    if (documentHidden()) return;
    clearRefreshTimer();
    const seq = ++viewSeq.current;
    try {
      const next = await unwrap(commands.botsTabView(bot, thread));
      if (seq !== viewSeq.current) return;
      setView(next);
      setLoadError(null);
    } catch (error) {
      if (seq !== viewSeq.current) return;
      setLoadError(errorMessage(error));
    }
  }, [bot, thread, clearRefreshTimer]);

  useEffect(() => {
    let disposed = false;
    viewSeq.current += 1;
    actionSeq.current += 1;
    busyRef.current = false;
    queueMicrotask(() => {
      if (!disposed) void loadView();
    });
    return () => {
      disposed = true;
      viewSeq.current += 1;
      actionSeq.current += 1;
      busyRef.current = false;
      clearRefreshTimer();
    };
  }, [loadView, clearRefreshTimer]);

  const threadKey = botThread(bot, thread);
  const currentTab = view?.tab ?? null;
  useEffect(() => {
    let disposed = false;
    const stops: Array<() => void> = [];
    const register = (promise: Promise<() => void>) => {
      void promise
        .then((stop) => {
          if (disposed) stop();
          else stops.push(stop);
        })
        .catch(() => undefined);
    };
    const refreshNow = () => {
      if (disposed || documentHidden()) return;
      clearRefreshTimer();
      void loadView();
    };
    const scheduleRefresh = () => {
      if (disposed || documentHidden()) return;
      if (refreshTimer.current !== null) return;
      refreshTimer.current = setTimeout(() => {
        refreshTimer.current = null;
        if (!disposed && !documentHidden()) void loadView();
      }, 0);
    };
    const onVisibility = () => {
      if (!documentHidden()) refreshNow();
    };
    if (typeof document !== "undefined") {
      document.addEventListener("visibilitychange", onVisibility);
    }
    register(
      events.browserControlChanged.listen(({ payload }) => {
        if (currentTab !== null && payload.page !== currentTab) return;
        scheduleRefresh();
      }),
    );
    register(
      events.browserTabStateChanged.listen(({ payload }) => {
        if (payload.state.owner.kind !== "bot") return;
        if (payload.state.owner.id === bot) scheduleRefresh();
      }),
    );
    register(
      events.browserRegistryChanged.listen(({ payload }) => {
        if (
          payload.instances.some(
            (instance) =>
              instance.owner.kind === "bot" && instance.owner.id === bot,
          )
        ) {
          scheduleRefresh();
        }
      }),
    );
    register(
      events.browserPagesChanged.listen(({ payload }) => {
        if (
          payload.pages.some(
            (page) => page.owner.kind === "bot" && page.owner.id === bot,
          ) ||
          (currentTab !== null &&
            !payload.pages.some((page) => page.id === currentTab))
        ) {
          scheduleRefresh();
        }
      }),
    );
    register(
      events.chatMessageAdded.listen(({ payload }) => {
        if (payload.thread === threadKey) scheduleRefresh();
      }),
    );
    register(
      events.botTurnsChanged.listen(({ payload }) => {
        if (payload.thread === threadKey) scheduleRefresh();
      }),
    );
    return () => {
      disposed = true;
      clearRefreshTimer();
      if (typeof document !== "undefined") {
        document.removeEventListener("visibilitychange", onVisibility);
      }
      for (const stop of stops) stop();
    };
  }, [bot, clearRefreshTimer, currentTab, loadView, threadKey]);

  const act = useCallback(
    async (choice: BotTabChoice, done: string): Promise<boolean> => {
      if (busyRef.current) return false;
      busyRef.current = true;
      const botKey = bot;
      const threadKey = thread;
      const seq = ++actionSeq.current;
      const current = () => seq === actionSeq.current;
      setBusy(true);
      setActionError(null);
      setSuccess(null);
      try {
        await unwrap(commands.botsTabAct(botKey, threadKey, choice));
        if (!current()) return false;
        busyRef.current = false;
        setBusy(false);
        setSuccess(done);
        if (choice.kind === "linkNewTab" || choice.kind === "authorizeTab") {
          setSelectedCandidate(null);
        }
        await loadView();
        return true;
      } catch (error) {
        if (!current()) return false;
        busyRef.current = false;
        setBusy(false);
        setActionError(errorMessage(error));
        void loadView();
        return false;
      }
    },
    [bot, thread, loadView],
  );

  const toggleExpanded = () => {
    if (expanded) {
      setExpanded(false);
      return;
    }
    setExpanded(true);
    setActionError(null);
    setSuccess(null);
    void loadView();
  };

  const refresh = () => {
    setActionError(null);
    void loadView();
  };

  if (view === null) {
    if (loadError === null) return null;
    return (
      <div className="shrink-0 px-6 pt-2">
        <section
          aria-label={text.region}
          data-bot-browser-tab=""
          data-bot-browser-tab-error=""
          className="flex min-w-0 items-center gap-2 rounded-lg border border-hairline bg-card px-2.5 py-1.5 text-ui text-card-foreground"
        >
          <p role="alert" className="min-w-0 flex-1 wrap-anywhere text-nested">
            {text.loadFailed} {loadError}
          </p>
          <Button type="button" size="xs" variant="outline" onClick={refresh}>
            {text.retry}
          </Button>
        </section>
      </div>
    );
  }

  if (!hasContext(view)) return null;

  const candidates = view.candidates;
  const unknown = view.unknown;
  const chosenCandidate =
    selectedCandidate !== null && candidates.includes(selectedCandidate)
      ? selectedCandidate
      : (candidates[0] ?? null);
  const stage = view.stage;
  const discardable = canDiscard(stage);
  const newTab = needsNewTab(stage);
  const readSinceReturn = view.readSinceReturn;

  const choose = (choice: BotTabChoice, done: string) => {
    void act(choice, done);
  };

  const linkSelected = () => {
    if (chosenCandidate === null) return;
    if (!candidates.includes(chosenCandidate)) return;
    choose({ kind: "linkNewTab", page: chosenCandidate }, text.linkedDone);
  };

  const authorizeSelected = () => {
    if (chosenCandidate === null) return;
    if (!candidates.includes(chosenCandidate)) return;
    choose(
      { kind: "authorizeTab", page: chosenCandidate },
      text.authorizedDone,
    );
  };

  const confirmDiscardAction = async () => {
    await act({ kind: "discard" }, text.discarded);
    setConfirmDiscard(false);
  };

  return (
    <div className="shrink-0 px-6 pt-2">
      <section
        aria-label={text.region}
        data-bot-browser-tab=""
        data-bot-browser-tab-stage={stage ?? "none"}
        data-bot-browser-tab-page={view.tab ?? undefined}
        data-bot-browser-tab-host={view.host ?? undefined}
        data-bot-browser-tab-paused={
          stage === "paused" || stage === "returned" ? "true" : undefined
        }
        aria-busy={busy || undefined}
        className="min-w-0 rounded-lg border border-hairline bg-card text-ui text-card-foreground"
      >
        <div className="flex min-h-8 min-w-0 items-center gap-2 px-2.5 py-1.5">
          <BrowsersIcon
            aria-hidden="true"
            weight="regular"
            className="size-3.5 shrink-0 text-muted-foreground"
          />
          <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-0.5">
            <span className="shrink-0 text-nested font-medium">
              {text.tabTitle}
            </span>
            <span
              data-bot-browser-tab-status=""
              className="min-w-0 truncate text-meta text-muted-foreground"
            >
              {statusSummary(view)}
            </span>
            {view.stage === null && unknown.length > 0 && (
              <span className="shrink-0 rounded-sm bg-warning/10 px-1.5 py-px text-meta text-warning">
                {text.unknownCount(unknown.length)}
              </span>
            )}
          </div>
          <Button
            type="button"
            size="xs"
            variant="ghost"
            data-bot-browser-tab-actions-toggle=""
            aria-label={text.actions}
            aria-expanded={expanded}
            aria-controls={expanded ? panelId : undefined}
            onClick={toggleExpanded}
          >
            {text.actionsShort}
          </Button>
        </div>
        {!expanded && loadError !== null && (
          <div
            role="alert"
            className="flex min-w-0 items-center gap-2 border-t border-hairline px-2.5 py-1.5 text-meta text-destructive"
          >
            <p className="min-w-0 flex-1 wrap-anywhere">
              {text.loadFailed} {loadError}
            </p>
            <Button type="button" size="xs" variant="outline" onClick={refresh}>
              {text.retry}
            </Button>
          </div>
        )}
        {expanded && (
          <div
            id={panelId}
            role="group"
            aria-label={text.actions}
            data-bot-browser-tab-actions=""
            className="grid max-h-[min(20rem,45dvh)] min-w-0 gap-2 overflow-y-auto border-t border-hairline px-2.5 py-2"
          >
            <div className="flex min-w-0 items-start gap-2">
              <p className="min-w-0 flex-1 wrap-anywhere text-nested text-foreground">
                {stageDescription(view)}
              </p>
              <Button
                type="button"
                size="xs"
                variant="outline"
                disabled={busy}
                onClick={refresh}
              >
                {text.refresh}
              </Button>
            </div>
            {view.host !== null && (
              <p className="text-meta text-muted-foreground">
                {text.hostLine(view.host)}
              </p>
            )}
            {stage === "returned" && (
              <div className="grid gap-1">
                <div>
                  <Button
                    type="button"
                    size="sm"
                    data-bot-browser-tab-action="resume"
                    aria-describedby={`${panelId}-resume-note`}
                    disabled={busy || !readSinceReturn}
                    onClick={() => {
                      if (readSinceReturn) {
                        choose({ kind: "resume" }, text.resumed);
                      }
                    }}
                  >
                    {text.resume}
                  </Button>
                </div>
                <p
                  id={`${panelId}-resume-note`}
                  className="text-meta text-muted-foreground"
                >
                  {readSinceReturn ? text.readReady : text.readFirst}
                </p>
              </div>
            )}
            {candidates.length > 0 && (
              <div className="grid gap-1.5">
                <p className="text-nested font-medium">
                  {text.candidatesTitle}
                </p>
                <p className="text-meta text-muted-foreground">
                  {newTab ? text.linkTabHint : text.authorizeHint}
                </p>
                <div className="grid gap-1">
                  <Label htmlFor={`${panelId}-candidate`}>
                    {text.selectTab}
                  </Label>
                  <Select
                    value={chosenCandidate?.toString() ?? ""}
                    disabled={busy || chosenCandidate === null}
                    onValueChange={(page) => {
                      const value = Number(page);
                      setSelectedCandidate(
                        candidates.includes(value) ? value : null,
                      );
                    }}
                  >
                    <SelectTrigger
                      id={`${panelId}-candidate`}
                      data-bot-browser-tab-candidate=""
                      className="w-full min-w-0 text-ui"
                    >
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent position="popper" align="start">
                      {candidates.map((page) => (
                        <SelectItem key={page} value={String(page)}>
                          {text.candidateLabel(page)}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </div>
                <div>
                  {newTab ? (
                    <Button
                      type="button"
                      size="sm"
                      data-bot-browser-tab-action="linkNewTab"
                      disabled={busy || chosenCandidate === null}
                      onClick={linkSelected}
                    >
                      {text.linkTab}
                    </Button>
                  ) : (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      data-bot-browser-tab-action="authorizeTab"
                      disabled={busy || chosenCandidate === null}
                      onClick={authorizeSelected}
                    >
                      {text.authorize}
                    </Button>
                  )}
                </div>
              </div>
            )}
            {newTab && candidates.length === 0 && (
              <p className="text-meta text-muted-foreground">
                {text.noCandidates}
              </p>
            )}
            {unknown.length > 0 && (
              <div
                role="group"
                aria-label={text.unknownTitle}
                className="grid gap-1.5"
              >
                <p className="text-nested font-medium">{text.unknownTitle}</p>
                <p className="text-meta text-muted-foreground">
                  {text.unknownHint}
                </p>
                <ul className="grid gap-1">
                  {unknown.map((callId) => (
                    <li
                      key={callId}
                      data-bot-browser-tab-unknown={callId}
                      className="flex min-w-0 flex-wrap items-center gap-2"
                    >
                      <span className="min-w-0 flex-1 truncate font-mono text-meta">
                        {text.unknownAction(callId)}
                      </span>
                      <Button
                        type="button"
                        size="xs"
                        variant="outline"
                        data-bot-browser-tab-action="settleUnknown"
                        disabled={busy}
                        onClick={() =>
                          choose(
                            {
                              kind: "settleUnknown",
                              callId,
                              happened: true,
                            },
                            text.settledHappened,
                          )
                        }
                      >
                        {text.happened}
                      </Button>
                      <Button
                        type="button"
                        size="xs"
                        variant="outline"
                        data-bot-browser-tab-action="settleUnknown"
                        disabled={busy}
                        onClick={() =>
                          choose(
                            {
                              kind: "settleUnknown",
                              callId,
                              happened: false,
                            },
                            text.settledDidNotHappen,
                          )
                        }
                      >
                        {text.didNotHappen}
                      </Button>
                    </li>
                  ))}
                </ul>
              </div>
            )}
            {discardable && (
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  data-bot-browser-tab-action="discard"
                  disabled={busy}
                  onClick={() => setConfirmDiscard(true)}
                >
                  {text.discard}
                </Button>
                <p className="min-w-0 flex-1 text-meta text-muted-foreground">
                  {text.discardHint}
                </p>
              </div>
            )}
            {loadError !== null && (
              <div
                role="alert"
                className="flex min-w-0 items-start gap-2 text-meta text-destructive"
              >
                <p className="min-w-0 flex-1 wrap-anywhere">
                  {text.loadFailed} {loadError}
                </p>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  onClick={refresh}
                >
                  {text.retry}
                </Button>
              </div>
            )}
            {actionError !== null && (
              <p
                role="alert"
                className="wrap-anywhere text-meta text-destructive"
              >
                {text.actionFailed} {actionError}
              </p>
            )}
            {success !== null && (
              <p
                role="status"
                aria-live="polite"
                className="wrap-anywhere text-meta text-muted-foreground"
              >
                {success}
              </p>
            )}
          </div>
        )}
      </section>
      {confirmDiscard && (
        <AlertDialog
          open
          onOpenChange={(open) => {
            if (!open && !busy) setConfirmDiscard(false);
          }}
        >
          <AlertDialogContent>
            <AlertDialogHeader>
              <AlertDialogTitle>{text.discardTitle}</AlertDialogTitle>
              <AlertDialogDescription>
                {text.discardBody}
              </AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>
              <AlertDialogCancel disabled={busy}>
                {text.cancel}
              </AlertDialogCancel>
              <AlertDialogAction
                disabled={busy}
                onClick={(event) => {
                  event.preventDefault();
                  void confirmDiscardAction();
                }}
              >
                {text.discardConfirm}
              </AlertDialogAction>
            </AlertDialogFooter>
          </AlertDialogContent>
        </AlertDialog>
      )}
    </div>
  );
}
