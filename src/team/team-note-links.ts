import type { TeamNoteLink } from "@/bindings";

/**
 * A note linked to a member of its worktree's team: the member gets the note as context. Links change no task and no
 * dependency, and no orchestrator: they are apart from the authority lines.
 */
export type NoteLink = TeamNoteLink;

/** The ids of the members a note is linked to, in the order the links are given. */
export function linkedMemberIds(
  links: readonly NoteLink[],
  worktree: string,
  note: string,
): string[] {
  return links
    .filter((link) => link.worktree === worktree && link.note === note)
    .map((link) => link.memberId);
}

/** The members of a worktree a note is not linked to yet: the choices for a new link. */
export function linkCandidates<T extends { id: string; worktree: string }>(
  members: readonly T[],
  worktree: string,
  linked: readonly string[],
): T[] {
  return members.filter(
    (member) => member.worktree === worktree && !linked.includes(member.id),
  );
}
