import { TEAM_CARD_GAP, TEAM_CARD_WIDTH } from "@/team/team-layout";

export const NOTE_WIDTH = TEAM_CARD_WIDTH;
const NOTE_PREFIX = "note:";

/** The top row is the row of the orchestrators, y 0 in the layout. A team with no orchestrator has its members there too. */
export const TOP_ROW_Y = 0;

/** A note's place in the top row: the member it follows, or null for the start of the row. There is no other place. */
export interface NoteSlot {
  note: string;
  after: string | null;
}

/** The members of the top row, by id: where the layout wants each one, and how wide it is. */
export type TopRowCards = ReadonlyMap<string, { x: number; width: number }>;

export function noteNodeId(name: string): string {
  return `${NOTE_PREFIX}${name}`;
}

export function noteNameOf(id: string): string | null {
  return id.startsWith(NOTE_PREFIX) ? id.slice(NOTE_PREFIX.length) : null;
}

/** The members of the top row from left to right, by where the layout wants them. */
function membersInRow(cards: TopRowCards): string[] {
  return [...cards.keys()].sort(
    (a, b) => (cards.get(a)?.x ?? 0) - (cards.get(b)?.x ?? 0),
  );
}

/** Where a row of members starts, before any note: the leftmost member's place, or 0 with none. */
function originOf(cards: TopRowCards): number {
  const first = membersInRow(cards)[0];
  return first === undefined ? 0 : (cards.get(first)?.x ?? 0);
}

/**
 * The top row, left to right: the members in the order given, each followed by the notes whose slot is after it, and the
 * notes at the start first. A note with no slot, or whose member is not on the row, goes last. Notes that share a place
 * keep the order of `slots`.
 */
export function topRowOrder(
  members: readonly string[],
  notes: readonly string[],
  slots: readonly NoteSlot[],
): string[] {
  const rank = new Map(slots.map((slot, index) => [slot.note, index]));
  const after = new Map(slots.map((slot) => [slot.note, slot.after]));
  const onRow = new Set(members);
  // undefined: no slot, or a member not on the row. Such a note goes last.
  const placeOf = (note: string): string | null | undefined => {
    const at = after.get(note);
    if (at === undefined) return undefined;
    return at === null || onRow.has(at) ? at : undefined;
  };
  const ordered = [...notes].sort(
    (a, b) =>
      (rank.get(a) ?? Number.MAX_SAFE_INTEGER) -
      (rank.get(b) ?? Number.MAX_SAFE_INTEGER),
  );
  const at = (wanted: string | null) =>
    ordered.filter((note) => placeOf(note) === wanted);
  const sequence = [...at(null)];
  for (const member of members) sequence.push(member, ...at(member));
  sequence.push(...ordered.filter((note) => placeOf(note) === undefined));
  return sequence;
}

/** The slots a row gives its notes: each note after the member before it, in the order of the row. */
export function slotsOf(
  sequence: readonly string[],
  notes: ReadonlySet<string>,
): NoteSlot[] {
  const slots: NoteSlot[] = [];
  let after: string | null = null;
  for (const id of sequence) {
    if (notes.has(id)) slots.push({ note: id, after });
    else after = id;
  }
  return slots;
}

/**
 * The left edges of a row in `sequence`, packed with the layout's card gap. A member keeps its wanted place unless a note
 * before it pushes it right. A note sits right after the entry before it, or left of the first member when it leads.
 */
function packTopRow(
  sequence: readonly string[],
  cards: TopRowCards,
): Map<string, number> {
  const origin = originOf(cards);
  const lefts = new Map<string, number>();
  let right: number | null = null;
  for (const id of sequence) {
    const card = cards.get(id);
    const floor: number | null = right === null ? null : right + TEAM_CARD_GAP;
    const x: number = card
      ? floor === null
        ? card.x
        : Math.max(card.x, floor)
      : (floor ?? origin - TEAM_CARD_GAP - NOTE_WIDTH);
    lefts.set(id, x);
    right = x + (card?.width ?? NOTE_WIDTH);
  }
  return lefts;
}

/** The left edge of every note and top-row member, in the order of `topRowOrder`. */
export function topRowLefts(
  cards: TopRowCards,
  notes: readonly string[],
  slots: readonly NoteSlot[],
): Map<string, number> {
  return packTopRow(topRowOrder(membersInRow(cards), notes, slots), cards);
}

function sameSlots(a: readonly NoteSlot[], b: readonly NoteSlot[]): boolean {
  return (
    a.length === b.length &&
    a.every((slot, index) => {
      const other = b[index];
      return (
        other !== undefined &&
        other.note === slot.note &&
        other.after === slot.after
      );
    })
  );
}

/**
 * The slots after a note is let go with its left edge at `left`: it takes the place whose left edge is nearest, among
 * the places the other notes and members leave. So a drag far away lands on the first or the last place. Returns
 * `slots` itself when the place does not change.
 */
export function noteSlotAt(
  cards: TopRowCards,
  notes: readonly string[],
  slots: readonly NoteSlot[],
  note: string,
  left: number,
): readonly NoteSlot[] {
  const base = topRowOrder(
    membersInRow(cards),
    notes.filter((id) => id !== note),
    slots,
  );
  const lefts = packTopRow(base, cards);
  let chosen = 0;
  let distance = Infinity;
  for (let k = 0; k <= base.length; k++) {
    const previous = base[k - 1];
    const slotLeft =
      previous === undefined
        ? originOf(cards) - TEAM_CARD_GAP - NOTE_WIDTH
        : (lefts.get(previous) ?? 0) +
          (cards.get(previous)?.width ?? NOTE_WIDTH) +
          TEAM_CARD_GAP;
    const off = Math.abs(left - slotLeft);
    if (off < distance) {
      chosen = k;
      distance = off;
    }
  }
  const sequence = [...base.slice(0, chosen), note, ...base.slice(chosen)];
  const next = slotsOf(sequence, new Set(notes));
  return sameSlots(next, slots) ? slots : next;
}

/**
 * The sides a line between a note and a member uses: the note's side that faces the member, and the member's side that
 * faces the note. A line never crosses its own card.
 */
export function notePortsOf(
  noteCentre: number,
  memberCentre: number,
): { note: "left" | "right"; member: "left" | "right" } {
  const memberRight = memberCentre > noteCentre;
  return {
    note: memberRight ? "right" : "left",
    member: memberRight ? "left" : "right",
  };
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
