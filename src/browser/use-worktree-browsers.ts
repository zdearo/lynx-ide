import { useMemo } from "react";

import type { PageOwner } from "@/bindings";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";

/** The browser instances a worktree or a bot owns. */
export function useOwnedBrowsers(owner: PageOwner | null) {
  const instances = useBrowserRegistry((state) => state.instances);
  const key = owner && ownerKey(owner);
  return useMemo(
    () => instances.filter((instance) => ownerKey(instance.owner) === key),
    [instances, key],
  );
}

export const ownerKey = (owner: PageOwner) =>
  owner.kind === "workspace"
    ? owner.worktreePath
    : owner.kind === "bot"
      ? `bot:${owner.id}`
      : owner.kind;

export function useWorktreeBrowsers(path: string | null) {
  return useOwnedBrowsers(
    path === null ? null : { kind: "workspace", worktreePath: path },
  );
}

/** Whether an agent is acting on one of the worktree's pages right now. */
export function useBrowserInUse(path: string | null) {
  const instances = useWorktreeBrowsers(path);
  return useBrowserRegistry((state) =>
    instances.some((instance) =>
      instance.tabs.some((tab) => {
        const page = state.states[tab.id]?.page;
        return page != null && state.agentActions[page] !== undefined;
      }),
    ),
  );
}
