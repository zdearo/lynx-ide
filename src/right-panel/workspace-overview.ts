import type { ChangedFile, LineCounts, QueryView } from "@/bindings";
import type { TeamActivity, TeamMember } from "@/team/team-fixtures";

/** The lines a worktree's changes add and remove, staged and unstaged both: the counts its Changes row shows. */
export function lineTotalsOf(files: readonly ChangedFile[]): LineCounts {
  const total: LineCounts = { added: 0, removed: 0 };
  for (const file of files) {
    for (const lines of [file.stagedLines, file.unstagedLines]) {
      if (!lines) continue;
      total.added += lines.added;
      total.removed += lines.removed;
    }
  }
  return total;
}

/** The newest activity of a team and the member that did it; null while no member has said anything. */
export function latestActivityOf(
  members: readonly TeamMember[],
): { member: TeamMember; activity: TeamActivity } | null {
  let latest: { member: TeamMember; activity: TeamActivity } | null = null;
  for (const member of members) {
    const { activity } = member;
    if (!activity.text || activity.at <= 0) continue;
    if (latest === null || activity.at > latest.activity.at) {
      latest = { member, activity };
    }
  }
  return latest;
}

/** The questions a member asks or is asked. */
export function queriesOfMember(
  views: readonly QueryView[],
  memberId: string,
): QueryView[] {
  return views.filter(
    ({ query }) => query.askerId === memberId || query.targetId === memberId,
  );
}
