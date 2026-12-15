import type { BrowserTabState, PageOwner } from "@/bindings";

/** The team fields needed to show who owns a tab and who it is shared with. */
export interface BrowserShareMember {
  id: string;
  worktree: string;
  kind: "agent" | "bot";
  role: string;
  harness?: string | null;
  sessionId?: string | null;
}

/** A plain shell has no agent to share a page with. */
export function isPlainBrowserShell(member: BrowserShareMember): boolean {
  return (
    member.kind === "agent" &&
    member.harness == null &&
    member.sessionId != null
  );
}

function sameWorktree(first: string, second: string): boolean {
  if (first === second) return true;
  const trim = (path: string) => path.replace(/[\\/]+$/, "");
  return trim(first) === trim(second);
}

/** The members a tab of this owner may be shared with: its own worktree's team, without loose shells. */
export function browserShareMembers<T extends BrowserShareMember>(
  owner: PageOwner,
  members: readonly T[],
): T[] {
  if (owner.kind !== "workspace") return [];
  return members.filter(
    (member) =>
      sameWorktree(member.worktree, owner.worktreePath) &&
      !isPlainBrowserShell(member),
  );
}

/** The member whose session owns this tab, when that member is still on the team. */
export function browserOwnerMember<T extends BrowserShareMember>(
  state: BrowserTabState | null,
  members: readonly T[],
): T | null {
  const session = state?.ownerSessionId ?? null;
  if (session === null) return null;
  return (
    members.find(
      (member) => member.kind === "agent" && member.sessionId === session,
    ) ?? null
  );
}

/** The members a tab is shared with right now, in the team's own order. */
export function browserSharedMembers<T extends BrowserShareMember>(
  state: BrowserTabState | null,
  members: readonly T[],
): T[] {
  const shared = new Set(state?.sharedMemberIds ?? []);
  if (shared.size === 0) return [];
  return members.filter((member) => shared.has(member.id));
}

/** Members a tab can still be shared with: everyone in its worktree except its owner and the ones already shared. */
export function browserShareTargets<T extends BrowserShareMember>(
  state: BrowserTabState | null,
  owner: PageOwner,
  members: readonly T[],
): T[] {
  const ownerMember = browserOwnerMember(state, members);
  const shared = new Set(state?.sharedMemberIds ?? []);
  return browserShareMembers(owner, members).filter(
    (member) => member.id !== ownerMember?.id && !shared.has(member.id),
  );
}
