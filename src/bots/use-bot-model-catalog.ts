import { useEffect, useMemo, useState } from "react";

import { commands, type BotModelCatalog } from "@/bindings";
import { REACHABLE_PROVIDERS, type BotProvider } from "@/bots/bot-colors";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";

type CatalogView =
  BotModelCatalog | { state: "loading"; models: []; detail: null };

interface CatalogSnapshot {
  request: object;
  catalog: BotModelCatalog;
}

/** An open picker owns its lookup. Nothing is cached across providers. */
export function useBotModelCatalog(provider: BotProvider, host?: string) {
  const [revision, setRevision] = useState(0);
  const [snapshot, setSnapshot] = useState<CatalogSnapshot | null>(null);
  const request = useMemo(
    () => ({ provider, host, revision }),
    [provider, host, revision],
  );

  useEffect(() => {
    if (!REACHABLE_PROVIDERS.includes(request.provider)) return;
    let current = true;
    unwrap(commands.botsModels(request.provider, request.host ?? null))
      .then((catalog) => {
        if (current) setSnapshot({ request, catalog });
      })
      .catch((error: unknown) => {
        if (current) {
          setSnapshot({
            request,
            catalog: {
              state: "unavailable",
              models: [],
              detail: errorMessage(error),
            },
          });
        }
      });
    return () => {
      current = false;
    };
  }, [request]);

  // Don't display old options even for the render before this request's effect runs.
  const catalog: CatalogView = !REACHABLE_PROVIDERS.includes(provider)
    ? { state: "unsupported", models: [], detail: null }
    : snapshot?.request === request
      ? snapshot.catalog
      : { state: "loading", models: [], detail: null };
  return { catalog, reload: () => setRevision((value) => value + 1) };
}
