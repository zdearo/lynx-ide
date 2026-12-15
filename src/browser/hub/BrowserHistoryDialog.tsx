import { useEffect, useRef, useState } from "react";
import {
  ArrowSquareOutIcon,
  GlobeSimpleIcon,
  TrashIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";

import {
  commands,
  type BrowserHistoryEntry,
  type BrowserInstanceInfo,
} from "@/bindings";
import { relativeTime } from "@/changes/commits/commit-time";
import { SidebarSearch } from "@/components/SidebarSearch";
import { TooltipIconButton } from "@/components/TooltipIconButton";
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
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { useNow } from "@/hooks/use-now";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { browserHubCopy } from "@/ui-copy/browser-hub";

import {
  TEMPORARY_BROWSER_PROFILE_ID,
  displayTitle,
  displayUrl,
} from "./browser-hub-model";

const copy = browserHubCopy.browserHub;
const HISTORY_LIST_LIMIT = 100;

function failureMessage(failure: unknown, fallback: string): string {
  const detail = errorMessage(failure).trim();
  return detail === "" ? fallback : `${fallback} ${detail}`;
}

interface HistoryResult {
  key: string;
  entries: BrowserHistoryEntry[];
  error: string | null;
}

interface HistoryActionError {
  key: string;
  message: string;
}

function historyKey(instanceId: string, query: string): string {
  return JSON.stringify([instanceId, query]);
}

export function BrowserHistoryDialog({
  instance,
  onClose,
  onOpenEntry,
}: {
  instance: BrowserInstanceInfo;
  onClose: () => void;
  onOpenEntry: (url: string) => Promise<void>;
}) {
  const temporary = instance.profileId === TEMPORARY_BROWSER_PROFILE_ID;
  const [query, setQuery] = useState("");
  const [result, setResult] = useState<HistoryResult | null>(null);
  const [actionError, setActionError] = useState<HistoryActionError | null>(
    null,
  );
  const [busyUrl, setBusyUrl] = useState<string | null>(null);
  const [clearing, setClearing] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const requestSeq = useRef(0);
  const mutationSeq = useRef(0);
  const now = useNow();
  const requestKey = historyKey(instance.id, query);
  const current = result !== null && result.key === requestKey ? result : null;
  const loading = !temporary && current === null;
  const entries: BrowserHistoryEntry[] = temporary
    ? []
    : (current?.entries ?? []);
  const error = temporary
    ? null
    : actionError !== null && actionError.key === requestKey
      ? actionError.message
      : (current?.error ?? null);

  useEffect(() => {
    if (temporary) return;
    const key = historyKey(instance.id, query);
    const request = requestSeq.current + 1;
    requestSeq.current = request;
    const mutation = mutationSeq.current;
    let cancelled = false;
    unwrap(
      commands.browserHistoryList(instance.id, query, HISTORY_LIST_LIMIT),
    ).then(
      (found) => {
        if (
          cancelled ||
          requestSeq.current !== request ||
          mutationSeq.current !== mutation
        ) {
          return;
        }
        setResult({ key, entries: found, error: null });
      },
      (failure: unknown) => {
        if (
          cancelled ||
          requestSeq.current !== request ||
          mutationSeq.current !== mutation
        ) {
          return;
        }
        setResult({
          key,
          entries: [],
          error: failureMessage(failure, copy.history.listFailed),
        });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [instance.id, query, temporary]);

  const busy = busyUrl !== null || clearing;

  async function openEntry(entry: BrowserHistoryEntry) {
    if (busy) return;
    const key = requestKey;
    setBusyUrl(entry.url);
    setActionError(null);
    try {
      await onOpenEntry(entry.url);
      setBusyUrl(null);
      onClose();
    } catch (failure) {
      setBusyUrl(null);
      setActionError({
        key,
        message: failureMessage(failure, copy.history.openFailed),
      });
    }
  }

  async function deleteEntry(entry: BrowserHistoryEntry) {
    if (busy) return;
    const key = requestKey;
    setBusyUrl(entry.url);
    setActionError(null);
    try {
      await unwrap(commands.browserHistoryDelete(instance.id, entry.url));
      mutationSeq.current += 1;
      setResult((previous) => {
        if (previous === null || previous.key !== key) return previous;
        return {
          ...previous,
          entries: previous.entries.filter(
            (candidate) => candidate.url !== entry.url,
          ),
          error: null,
        };
      });
    } catch (failure) {
      setActionError({
        key,
        message: failureMessage(failure, copy.history.deleteFailed),
      });
    } finally {
      setBusyUrl(null);
    }
  }

  async function clearHistory() {
    if (clearing) return;
    const key = requestKey;
    setClearing(true);
    setActionError(null);
    try {
      await unwrap(commands.browserHistoryClear(instance.id));
      mutationSeq.current += 1;
      setResult({ key, entries: [], error: null });
      setConfirmClear(false);
    } catch (failure) {
      setActionError({
        key,
        message: failureMessage(failure, copy.history.clearFailed),
      });
      setConfirmClear(false);
    } finally {
      setClearing(false);
    }
  }

  const filtered = query.trim() !== "";

  return (
    <>
      <Dialog
        open
        onOpenChange={(open) => {
          if (!open && !busy) onClose();
        }}
      >
        <DialogContent className="sm:max-w-xl">
          <DialogHeader>
            <DialogTitle>{copy.history.title}</DialogTitle>
            <DialogDescription>
              {temporary
                ? copy.history.temporaryTitle
                : copy.history.description}
            </DialogDescription>
          </DialogHeader>

          {temporary ? (
            <div className="flex items-start gap-2 rounded-lg border border-hairline bg-muted/25 px-3 py-2.5">
              <GlobeSimpleIcon
                aria-hidden="true"
                className="mt-0.5 size-4 shrink-0 text-muted-foreground"
              />
              <p className="text-nested text-muted-foreground">
                {copy.history.temporaryBody}
              </p>
            </div>
          ) : (
            <>
              <div className="flex min-w-0 items-center gap-2">
                <div className="min-w-0 flex-1">
                  <SidebarSearch
                    compact
                    disabled={busy}
                    aria-label={copy.history.searchLabel}
                    placeholder={copy.history.searchPlaceholder}
                    value={query}
                    onChange={(event) => {
                      setQuery(event.target.value);
                      setActionError(null);
                    }}
                  />
                </div>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={loading || busy}
                  onClick={() => setConfirmClear(true)}
                >
                  <TrashIcon aria-hidden="true" />
                  {copy.history.clear}
                </Button>
              </div>

              {error !== null && (
                <div
                  role="alert"
                  className="flex items-start gap-2 rounded-md border border-destructive/30 bg-destructive/10 px-3 py-2 text-nested text-destructive"
                >
                  <WarningCircleIcon
                    aria-hidden="true"
                    className="mt-0.5 size-3.5 shrink-0"
                  />
                  <p className="min-w-0 flex-1 wrap-anywhere">{error}</p>
                </div>
              )}

              <div className="max-h-[min(24rem,55vh)] min-h-32 overflow-y-auto rounded-lg border border-hairline">
                {loading ? (
                  <p
                    role="status"
                    className="px-3 py-6 text-center text-nested text-muted-foreground"
                  >
                    {copy.history.loading}
                  </p>
                ) : entries.length === 0 ? (
                  <div className="grid justify-items-center gap-1 px-4 py-8 text-center">
                    <p className="text-ui font-medium">
                      {filtered
                        ? copy.history.filteredTitle
                        : copy.history.emptyTitle}
                    </p>
                    <p className="text-nested text-muted-foreground">
                      {filtered
                        ? copy.history.filteredBody
                        : copy.history.emptyBody}
                    </p>
                  </div>
                ) : (
                  <ul className="divide-y divide-hairline">
                    {entries.map((entry) => {
                      const title =
                        displayTitle(entry.title) ||
                        displayUrl(entry.url) ||
                        copy.history.untitled;
                      const url = displayUrl(entry.url);
                      return (
                        <li
                          key={entry.url}
                          className="flex min-w-0 items-start gap-2 px-3 py-2"
                        >
                          <div className="min-w-0 flex-1">
                            <p
                              className="truncate text-ui font-medium"
                              title={title}
                            >
                              {title}
                            </p>
                            <p
                              className="truncate font-mono text-meta text-muted-foreground"
                              title={url || entry.url}
                            >
                              {url || copy.history.noAddress}
                            </p>
                            <p className="mt-0.5 text-meta text-muted-foreground">
                              {copy.history.visited(
                                relativeTime(entry.visitedAt, now),
                                entry.visits,
                              )}
                            </p>
                          </div>
                          <div className="flex shrink-0 items-center gap-1">
                            <Button
                              type="button"
                              size="xs"
                              variant="outline"
                              disabled={busy}
                              aria-label={copy.history.openInNewTab}
                              onClick={() => void openEntry(entry)}
                            >
                              <ArrowSquareOutIcon aria-hidden="true" />
                              {copy.history.openInNewTab}
                            </Button>
                            <TooltipIconButton
                              label={copy.history.deleteLabel(title)}
                              disabled={busy}
                              onClick={() => void deleteEntry(entry)}
                            >
                              <TrashIcon aria-hidden="true" />
                            </TooltipIconButton>
                          </div>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </div>
            </>
          )}

          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={onClose}
            >
              {copy.history.close}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {confirmClear && (
        <AlertDialog
          open
          onOpenChange={(open) => {
            if (!open && !clearing) setConfirmClear(false);
          }}
        >
          <AlertDialogContent>
            <AlertDialogHeader>
              <AlertDialogTitle>{copy.history.clearTitle}</AlertDialogTitle>
              <AlertDialogDescription>
                {copy.history.clearBody}
              </AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>
              <AlertDialogCancel disabled={clearing}>
                {copy.history.clearCancel}
              </AlertDialogCancel>
              <AlertDialogAction
                variant="destructive"
                disabled={clearing}
                onClick={(event) => {
                  event.preventDefault();
                  void clearHistory();
                }}
              >
                {clearing ? copy.history.clearing : copy.history.clearConfirm}
              </AlertDialogAction>
            </AlertDialogFooter>
          </AlertDialogContent>
        </AlertDialog>
      )}
    </>
  );
}
