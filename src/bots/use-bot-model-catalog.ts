import { useEffect, useMemo, useState } from "react";

import { commands, type BotModelCatalog } from "@/bindings";
import { REACHABLE_PROVIDERS, type BotProvider } from "@/bots/bot-colors";
import { useChatGptAuthStore } from "@/bots/chatgpt-auth-store";
import { useConfigStore } from "@/config/config-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";

type CatalogView =
  BotModelCatalog | { state: "loading"; models: []; detail: null };

interface CatalogSnapshot {
  request: object;
  catalog: BotModelCatalog;
}

/** An open picker owns its lookup. Nothing is cached across providers or account changes. */
export function useBotModelCatalog(provider: BotProvider) {
  // An auth event can refer to a new grant for the same email, so keep the whole snapshot as the identity.
  const auth = useChatGptAuthStore((state) =>
    provider === "chatgpt" ? state.status : null,
  );
  const enabled = useConfigStore((state) =>
    provider === "chatgpt"
      ? state.snapshot?.config.bots.chatgpt.enabled
      : undefined,
  );
  const [revision, setRevision] = useState(0);
  const [snapshot, setSnapshot] = useState<CatalogSnapshot | null>(null);
  const request = useMemo(
    () => ({ provider, auth, enabled, revision }),
    [provider, auth, enabled, revision],
  );

  useEffect(() => {
    if (!REACHABLE_PROVIDERS.includes(request.provider)) return;
    let current = true;
    unwrap(commands.botsModels(request.provider))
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
