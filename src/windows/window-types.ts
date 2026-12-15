export type WindowClaimKind =
  "workspace" | "project" | "worktree" | "terminal" | "bot";

export interface WindowClaim {
  kind: WindowClaimKind;
  id: string;
}

export interface WindowInfo {
  label: string;
  number: number;
  claims: WindowClaim[];
}

export interface WindowSnapshot {
  label: string;
  windows: WindowInfo[];
}

const CLAIM_KINDS: readonly WindowClaimKind[] = [
  "workspace",
  "project",
  "worktree",
  "terminal",
  "bot",
];

export function isWindowClaimKind(value: string): value is WindowClaimKind {
  return (CLAIM_KINDS as readonly string[]).includes(value);
}

export function sameClaim(a: WindowClaim, b: WindowClaim): boolean {
  return a.kind === b.kind && a.id === b.id;
}
