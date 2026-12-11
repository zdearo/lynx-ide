import type { TerminalInfo } from "@/bindings";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import type { TeamMember, TeamStatus, WorkerState } from "@/team/team-fixtures";

/**
 * The session a member runs in, when it is an agent whose session is still running. Bots have no session.
 */
export function liveSessionOf(
  member: TeamMember,
  sessions: readonly TerminalInfo[],
): TerminalInfo | undefined {
  if (member.kind !== "agent" || member.sessionId === null) return undefined;
  return sessions.find(
    (session) => session.id === member.sessionId && session.running,
  );
}

/** The status an agent's card shows, from its session: what the agent reports while it runs, "closed" once the session is gone or its program ended. */
export function statusOfSession(session: TerminalInfo | undefined): TeamStatus {
  if (session?.restorable && isSshWorktreeKey(session.worktreePath))
    return "disconnected";
  if (!session?.running) return "closed";
  return session.agentStatus ?? "idle";
}

/** The status a worker's card shows: its worker state, where a stopped worker reads as closed. */
export function statusOfWorker(workerState: WorkerState): TeamStatus {
  switch (workerState) {
    case "running":
      return "working";
    case "done":
      return "done";
    case "failed":
      return "failed";
    case "stopped":
      return "closed";
  }
}

/**
 * A member's status as its card shows it now: its worker's state, else its agent's session, else the status it has.
 * Read when it is drawn: the team store keeps no copy of what the sessions say.
 */
function statusNow(
  member: TeamMember,
  sessions: readonly TerminalInfo[],
): TeamStatus {
  const session =
    member.kind === "agent" && member.sessionId !== null
      ? sessions.find((candidate) => candidate.id === member.sessionId)
      : undefined;
  if (member.workerState !== null) {
    // A hook asking for approval must be visible on the remote worker card.
    // Merely waiting at a prompt does not finish its assigned task.
    if (
      member.workerState === "running" &&
      session?.running &&
      isSshWorktreeKey(session.worktreePath) &&
      session.agentStatus === "needsYou"
    ) {
      return "needsYou";
    }
    return statusOfWorker(member.workerState);
  }
  if (member.kind !== "agent" || member.sessionId === null)
    return member.status;
  return statusOfSession(session);
}

/**
 * The members with each card's status as it is now. Returns the same array when no status changed, so the team
 * canvas keeps its layout.
 */
export function membersNow(
  members: TeamMember[],
  sessions: readonly TerminalInfo[],
): TeamMember[] {
  let changed = false;
  const next = members.map((member) => {
    const status = statusNow(member, sessions);
    if (status === member.status) return member;
    changed = true;
    return { ...member, status };
  });
  return changed ? next : members;
}
