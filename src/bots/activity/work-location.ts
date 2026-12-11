import type { Repo, WorktreeInfo } from "@/bindings";
import { copy } from "@/ui-copy";

const text = copy.bots.projectContext;

export type WorkLocation = {
  project: string | null;
  host: string;
  checkout: string;
};

export function workLocationIndex(
  repos: Repo[],
  worktrees: Record<string, WorktreeInfo[]>,
): Map<string, WorkLocation> {
  const locations = new Map<string, WorkLocation>();
  for (const repo of repos) {
    for (const tree of worktrees[repo.id] ?? []) {
      if (tree.prunable) continue;
      locations.set(tree.path, {
        project: repo.name,
        host: tree.destination?.label ?? text.localHost,
        checkout: tree.branch ?? tree.name,
      });
    }
  }
  return locations;
}

export function describeWorkLocation(location?: WorkLocation) {
  return location
    ? [location.project, location.checkout, location.host]
        .filter(Boolean)
        .join(" · ")
    : text.unavailableCheckout;
}
