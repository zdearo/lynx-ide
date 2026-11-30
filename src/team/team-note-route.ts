import type { Box } from "@/team/team-canvas-model";
import type { TeamPosition } from "@/team/team-layout";
import { notePortsOf } from "@/team/team-note-placement";

const CLEARANCE = 6;
const STUB = 10;

function clearLeg(a: TeamPosition, b: TeamPosition, boxes: readonly Box[]) {
  const x1 = Math.min(a.x, b.x);
  const x2 = Math.max(a.x, b.x);
  const y1 = Math.min(a.y, b.y);
  const y2 = Math.max(a.y, b.y);
  return boxes.every(
    (box) => x2 <= box.x1 || x1 >= box.x2 || y2 <= box.y1 || y1 >= box.y2,
  );
}

function clearPath(path: readonly TeamPosition[], boxes: readonly Box[]) {
  return path.every(
    (point, index) => index === 0 || clearLeg(path[index - 1], point, boxes),
  );
}

function withClearance({ x1, x2, y1, y2 }: Box): Box {
  return {
    x1: x1 - CLEARANCE,
    x2: x2 + CLEARANCE,
    y1: y1 - CLEARANCE,
    y2: y2 + CLEARANCE,
  };
}

function simplify(path: readonly TeamPosition[]): TeamPosition[] {
  const result: TeamPosition[] = [];
  for (const next of path) {
    const last = result.at(-1);
    if (last?.x === next.x && last.y === next.y) continue;
    const before = result.at(-2);
    if (
      before &&
      last &&
      ((before.x === last.x && last.x === next.x) ||
        (before.y === last.y && last.y === next.y))
    ) {
      result.pop();
    }
    result.push(next);
  }
  return result;
}

/**
 * Finds an orthogonal route between the facing side ports. Prefer one horizontal
 * lane, then use separate lanes joined outside the cards if the rows block it.
 * A card held across a port can temporarily leave no clear departure.
 */
export function routeNoteLink(
  note: Box,
  member: Box,
  obstacles: readonly Box[],
): TeamPosition[] | null {
  const ports = notePortsOf(
    (note.x1 + note.x2) / 2,
    (member.x1 + member.x2) / 2,
  );
  const sign = ports.note === "right" ? 1 : -1;
  const start = {
    x: sign === 1 ? note.x2 : note.x1,
    y: (note.y1 + note.y2) / 2,
  };
  const end = {
    x: sign === 1 ? member.x1 : member.x2,
    y: (member.y1 + member.y2) / 2,
  };
  const from = { x: start.x + sign * STUB, y: start.y };
  const to = { x: end.x - sign * STUB, y: end.y };
  const other = obstacles.map(withClearance);
  const noteBox = withClearance(note);
  const memberBox = withClearance(member);
  if (
    !clearLeg(start, from, [memberBox, ...other]) ||
    !clearLeg(to, end, [noteBox, ...other])
  )
    return null;

  const boxes = [noteBox, memberBox, ...other];
  const lanes = [
    ...new Set([from.y, to.y, ...boxes.flatMap(({ y1, y2 }) => [y1, y2])]),
  ];
  const cost = (y: number) => Math.abs(y - from.y) + Math.abs(y - to.y);
  lanes.sort((a, b) => cost(a) - cost(b));
  for (const y of lanes) {
    const path = [from, { x: from.x, y }, { x: to.x, y }, to];
    if (clearPath(path, boxes)) return simplify([start, ...path, end]);
  }

  const outside = [
    Math.min(...boxes.map(({ x1 }) => x1)),
    Math.max(...boxes.map(({ x2 }) => x2)),
  ];
  let best: { path: TeamPosition[]; length: number } | undefined;
  for (const x of outside) {
    const reach = (port: TeamPosition) => {
      const sorted = [...lanes].sort(
        (a, b) => Math.abs(a - port.y) - Math.abs(b - port.y),
      );
      return sorted.find((y) =>
        clearPath([port, { x: port.x, y }, { x, y }], boxes),
      );
    };
    const first = reach(from);
    const last = reach(to);
    if (first === undefined || last === undefined) continue;
    const length =
      Math.abs(from.y - first) +
      Math.abs(from.x - x) +
      Math.abs(first - last) +
      Math.abs(to.x - x) +
      Math.abs(to.y - last);
    if (!best || length < best.length) {
      best = {
        path: [
          start,
          from,
          { x: from.x, y: first },
          { x, y: first },
          { x, y: last },
          { x: to.x, y: last },
          to,
          end,
        ],
        length,
      };
    }
  }
  return best ? simplify(best.path) : null;
}

/** Cytoscape positions bends relative to the line between the two node centres. */
export function noteSegments(
  route: readonly TeamPosition[],
  source: TeamPosition,
  target: TeamPosition,
) {
  const dx = target.x - source.x;
  const dy = target.y - source.y;
  const length = Math.hypot(dx, dy);
  if (length === 0) return null;
  const bends = route.slice(1, -1);
  return {
    weights: bends.map(
      ({ x, y }) => ((x - source.x) * dx + (y - source.y) * dy) / length ** 2,
    ),
    distances: bends.map(
      ({ x, y }) => (-(x - source.x) * dy + (y - source.y) * dx) / length,
    ),
  };
}
