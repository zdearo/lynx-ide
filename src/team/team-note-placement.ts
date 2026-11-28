import { TEAM_CARD_WIDTH, type TeamPosition } from "@/team/team-layout";
import type { CardSize } from "@/team/team-canvas-model";

export const NOTE_WIDTH = TEAM_CARD_WIDTH;
const NOTE_GAP = 40;
const NOTE_PREFIX = "note:";

export function noteNodeId(name: string): string {
  return `${NOTE_PREFIX}${name}`;
}

export function noteNameOf(id: string): string | null {
  return id.startsWith(NOTE_PREFIX) ? id.slice(NOTE_PREFIX.length) : null;
}

/** Stack the notes beside the visible team, allowing room for each card's measured content. */
export function placeNotes(
  cards: Iterable<{ corner: TeamPosition; size: CardSize }>,
  notes: readonly { id: string; height: number }[],
): Map<string, TeamPosition> {
  let right = -Infinity;
  let top = Infinity;
  for (const { corner, size } of cards) {
    right = Math.max(right, corner.x + size.width);
    top = Math.min(top, corner.y);
  }
  const x = right === -Infinity ? 0 : right + NOTE_GAP;
  let y = top === Infinity ? 0 : top;
  return new Map(
    notes.map(({ id, height }) => {
      const corner = { x, y };
      y += height + NOTE_GAP;
      return [id, corner];
    }),
  );
}

/**
 * The edges that join each note to the members it is linked to, when both are drawn. They are apart from the team's
 * own lines: they never change who orchestrates whom, nor a task.
 */
export function noteEdgesOf(
  links: readonly { worktree: string; note: string; memberId: string }[],
  worktree: string,
  isDrawn: (id: string) => boolean,
): { id: string; source: string; target: string }[] {
  const edges: { id: string; source: string; target: string }[] = [];
  for (const link of links) {
    const source = noteNodeId(link.note);
    if (
      link.worktree !== worktree ||
      !isDrawn(source) ||
      !isDrawn(link.memberId)
    ) {
      continue;
    }
    edges.push({
      id: `${source}->${link.memberId}`,
      source,
      target: link.memberId,
    });
  }
  return edges;
}
