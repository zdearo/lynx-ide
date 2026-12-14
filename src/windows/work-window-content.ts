import type { WindowClaim } from "@/windows/window-types";

export type WorkWindowPane =
  | { key: "workspace"; kind: "workspace" }
  | { key: `terminal:${string}`; kind: "terminal"; id: string }
  | { key: `bot:${string}`; kind: "bot"; id: string };

export interface WorkWindowContentModel {
  panes: WorkWindowPane[];
  hasWorkspace: boolean;
  terminalIds: string[];
  botIds: string[];
}

export type WorkWindowContentKind =
  | { kind: "workspace" }
  | { kind: "terminals"; ids: string[] }
  | { kind: "bots"; ids: string[] }
  | { kind: "mixed"; panes: WorkWindowPane[] }
  | { kind: "empty" };

function uniqueIds(ids: string[]): string[] {
  return [...new Set(ids)];
}

/**
 * Every content a secondary window owns, in a stable order: the workspace when it owns a
 * workspace, project or worktree claim, then each detached terminal, then each detached bot.
 * Mixed claims keep every pane instead of discarding one kind in favour of another.
 */
export function workWindowContent(
  claims: readonly WindowClaim[],
): WorkWindowContentModel {
  const hasWorkspace = claims.some(
    (claim) =>
      claim.kind === "workspace" ||
      claim.kind === "project" ||
      claim.kind === "worktree",
  );
  const terminalIds = uniqueIds(
    claims
      .filter((claim) => claim.kind === "terminal")
      .map((claim) => claim.id),
  );
  const botIds = uniqueIds(
    claims.filter((claim) => claim.kind === "bot").map((claim) => claim.id),
  );
  const panes: WorkWindowPane[] = [];
  if (hasWorkspace) panes.push({ key: "workspace", kind: "workspace" });
  for (const id of terminalIds)
    panes.push({ key: `terminal:${id}`, kind: "terminal", id });
  for (const id of botIds) panes.push({ key: `bot:${id}`, kind: "bot", id });
  return { panes, hasWorkspace, terminalIds, botIds };
}

/** Compact classification kept for callers that only need what kind of window this is. */
export function workWindowContentKind(
  claims: readonly WindowClaim[],
): WorkWindowContentKind {
  const model = workWindowContent(claims);
  if (model.panes.length === 0) return { kind: "empty" };
  if (
    model.hasWorkspace &&
    model.terminalIds.length === 0 &&
    model.botIds.length === 0
  )
    return { kind: "workspace" };
  if (
    !model.hasWorkspace &&
    model.terminalIds.length > 0 &&
    model.botIds.length === 0
  )
    return { kind: "terminals", ids: model.terminalIds };
  if (
    !model.hasWorkspace &&
    model.botIds.length > 0 &&
    model.terminalIds.length === 0
  )
    return { kind: "bots", ids: model.botIds };
  return { kind: "mixed", panes: model.panes };
}
