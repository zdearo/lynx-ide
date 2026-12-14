import type { TeamMember } from "@/team/team-fixtures";
import type { WindowClaim } from "@/windows/window-types";

/** The item a Team card moves between windows: its terminal, its bot, or its worktree. */
export function teamMemberWindowClaim(member: TeamMember): WindowClaim {
  if (member.kind === "bot") return { kind: "bot", id: member.botId };
  if (member.sessionId) return { kind: "terminal", id: member.sessionId };
  return { kind: "worktree", id: member.worktree };
}
