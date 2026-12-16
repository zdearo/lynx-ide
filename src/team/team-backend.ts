import { commands, events, type NewTeamMember } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";

/** The team's commands. Each one resolves to its value, or rejects with the message the backend gives. */
export const teamBackend = {
  snapshot: () => unwrap(commands.teamSnapshot()),
  /** An agent comes with its worktree and the session started in it; a bot comes with its worktree only. */
  addMember: (member: NewTeamMember) => unwrap(commands.teamAddMember(member)),
  roleProfiles: (member: string) => unwrap(commands.teamRoleProfiles(member)),
  readRoleProfile: (member: string, id: string) =>
    unwrap(commands.teamReadRoleProfile(member, id)),
  saveRoleProfile: (
    member: string,
    id: string,
    instructions: string,
    expected: string | null,
  ) => unwrap(commands.teamSaveRoleProfile(member, id, instructions, expected)),
  useRoleProfile: (
    member: string,
    id: string | null,
    revision: string | null,
  ) => unwrap(commands.teamUseRoleProfile(member, id, revision)),
  setRole: (memberId: string, role: string) =>
    unwrap(commands.teamSetRole(memberId, role)),
  setParent: (memberId: string, parentId: string | null) =>
    unwrap(commands.teamSetParent(memberId, parentId)),
  setOrchestrator: (memberId: string, orchestrator: boolean) =>
    unwrap(commands.teamSetOrchestrator(memberId, orchestrator)),
  /** Removes the member. Returns the terminal session it ran in, so the caller can close it. */
  dismissMember: (memberId: string): Promise<string | null> =>
    unwrap(commands.teamDismissMember(memberId)),
  setLinked: (a: string, b: string, linked: boolean) =>
    unwrap(commands.teamSetLinked(a, b, linked)),
  /** Opens or closes a member's branch in the team tree. The flag comes back with the team. */
  setExpanded: (memberId: string, expanded: boolean) =>
    unwrap(commands.teamSetExpanded(memberId, expanded)),
  /**
   * Creates a note, or replaces its text when it still reads `expected` (null for a new note). False means it moved
   * on meanwhile: nothing was written, and the screen keeps its text.
   */
  saveNote: (
    worktree: string,
    name: string,
    expected: string | null,
    content: string,
  ): Promise<boolean> =>
    unwrap(commands.teamNoteSave(worktree, name, expected, content)),
  deleteNote: (worktree: string, name: string) =>
    unwrap(commands.teamNoteDelete(worktree, name)),
  linkNote: (worktree: string, name: string, memberId: string) =>
    unwrap(commands.teamNoteLink(worktree, name, memberId)),
  unlinkNote: (worktree: string, name: string, memberId: string) =>
    unwrap(commands.teamNoteUnlink(worktree, name, memberId)),
};

/** Calls `handler` each time the backend changed the team. Returns the function that stops listening. */
export function onTeamChanged(handler: () => void): () => void {
  const listening = events.teamChanged.listen(() => handler());
  return () => void listening.then((unlisten) => unlisten());
}
