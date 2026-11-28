/**
 * The line from a step to a step that waits for it: an arrow from each task it depends on to the task that waits.
 * It is apart from the hierarchy, the pairs and the notes: a wait changes no orchestrator and no task.
 */
export interface WaitEdge {
  id: string;
  from: string;
  to: string;
}

export function waitEdgesOf(
  members: readonly {
    id: string;
    worktree: string;
    dependsOn: readonly string[];
  }[],
  isDrawn: (id: string) => boolean,
): WaitEdge[] {
  const worktreeOf = new Map(
    members.map((member) => [member.id, member.worktree]),
  );
  const edges: WaitEdge[] = [];
  for (const member of members) {
    for (const from of member.dependsOn) {
      // A wait only joins tasks of one worktree, as the backend keeps them.
      if (
        worktreeOf.get(from) !== member.worktree ||
        !isDrawn(from) ||
        !isDrawn(member.id)
      ) {
        continue;
      }
      edges.push({ id: `wait:${from}->${member.id}`, from, to: member.id });
    }
  }
  return edges;
}
