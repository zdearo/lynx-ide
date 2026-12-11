import { useCallback, useEffect, useRef, useState } from "react";

import { commands, type CatalogRequest, type CatalogView } from "@/bindings";
import { browserSignInUrl } from "@/bots/connections/bot-catalog-model";
import { unwrap } from "@/lib/ipc-result";
import { botCatalog as text } from "@/ui-copy/bot-catalog";

const changed = new EventTarget();

export function useBotCatalog(botId: string | null) {
  const [view, setView] = useState<CatalogView>();
  const [initialError, setInitialError] = useState(false);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const clearProblem = useCallback(() => setProblem(""), []);
  const live = useRef(true);
  const running = useRef(false);

  const run = useCallback(
    async (request: CatalogRequest): Promise<CatalogView | undefined> => {
      if (running.current) return;
      running.current = true;
      setBusy(true);
      setProblem("");
      try {
        const next = await unwrap(commands.botsCatalog(botId, request));
        if (
          [
            "finishGitHub",
            "poll",
            "disconnect",
            "assign",
            "revoke",
            "revokeRepository",
          ].includes(request.action) &&
          !next.prompt
        ) {
          changed.dispatchEvent(new Event("catalog"));
        }
        if (!live.current) return;
        setView(next);
        if (request.action === "list") setInitialError(false);
        if (request.action === "start" && next.prompt) {
          const url = browserSignInUrl(next.prompt.provider, next.prompt.url);
          if (!url) {
            setProblem(text.account.formatError);
            return;
          }
          await unwrap(commands.openLink(url));
        }
        return next;
      } catch (error) {
        if (!live.current) return;
        if (request.action === "list") setInitialError(true);
        else
          setProblem(
            error instanceof Error ? error.message : text.account.error,
          );
      } finally {
        running.current = false;
        if (live.current) setBusy(false);
      }
    },
    [botId],
  );

  useEffect(() => {
    live.current = true;
    // A new panel subscribes after mounting. Clear the scheduled read when a
    // Strict Mode probe or quick bot switch discards this panel.
    const refresh = () => {
      if (!running.current) void run({ action: "list" });
    };
    const timer = window.setTimeout(refresh, 0);
    changed.addEventListener("catalog", refresh);
    return () => {
      window.clearTimeout(timer);
      changed.removeEventListener("catalog", refresh);
      live.current = false;
    };
  }, [run]);

  const { prompt } = view ?? {};
  useEffect(() => {
    if (!prompt || prompt.needsConnectionCode || busy || problem) return;
    const after = Math.max(1, prompt.retryAfterSecs);
    const timer = window.setTimeout(
      () => void run({ action: "poll", flowId: prompt.id }),
      after * 1000,
    );
    return () => window.clearTimeout(timer);
  }, [busy, problem, prompt, run]);

  async function reopen() {
    if (running.current || !prompt) return;
    const url = browserSignInUrl(prompt.provider, prompt.url);
    if (!url) {
      setProblem(text.account.formatError);
      return;
    }
    try {
      await unwrap(commands.openLink(url));
      if (live.current) setProblem("");
    } catch {
      if (live.current) setProblem(text.account.error);
    }
  }

  return { view, busy, problem, initialError, run, reopen, clearProblem };
}
