import { useMemo } from "react";

import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";

/** The browser instances a worktree owns. */
export function useWorktreeBrowsers(path: string | null) {
  const instances = useBrowserRegistry((state) => state.instances);
  return useMemo(
    () =>
      instances.filter(
        ({ owner }) =>
          owner.kind === "workspace" && owner.worktreePath === path,
      ),
    [instances, path],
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
