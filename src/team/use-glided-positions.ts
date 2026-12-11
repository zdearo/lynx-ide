import { useEffect, useRef } from "react";

import type { TeamPosition } from "@/team/team-layout";

export const TEAM_CARD_MOTION_MS = 180;
const MAX_GLIDE_FRAME_MS = 50;

/** Where each card is `t` (0 to 1) of the way from `from` to `to`, easing out. A card with no start goes straight to its target. */
export function glidePositions(
  from: ReadonlyMap<string, TeamPosition>,
  to: ReadonlyMap<string, TeamPosition>,
  t: number,
): Map<string, TeamPosition> {
  const eased = 1 - (1 - t) ** 3;
  const next = new Map<string, TeamPosition>();
  for (const [id, target] of to) {
    const start = from.get(id) ?? target;
    next.set(id, {
      x: start.x + (target.x - start.x) * eased,
      y: start.y + (target.y - start.y) * eased,
    });
  }
  return next;
}

/** Moves only the cards whose targets changed, keeping the last drawn corners for a drag or a retarget. */
export function useGlidedPositions(
  targets: ReadonlyMap<string, TeamPosition>,
  held: { id: string; position: TeamPosition } | null,
  moveCards: (positions: ReadonlyMap<string, TeamPosition>) => void,
) {
  const shown = useRef(new Map(targets));
  const heldId = useRef<string | null>(null);

  useEffect(() => {
    heldId.current = held?.id ?? null;
    if (!held) return;
    const current = shown.current.get(held.id);
    if (current?.x === held.position.x && current.y === held.position.y) return;
    shown.current.set(held.id, held.position);
    moveCards(new Map([[held.id, held.position]]));
  }, [held, moveCards]);

  useEffect(() => {
    const from = shown.current;
    const next = new Map(targets);
    const moving = new Map<string, TeamPosition>();
    for (const [id, target] of targets) {
      const start = from.get(id);
      if (!start) continue; // New cards appear at their targets.
      if (id === heldId.current) {
        next.set(id, start);
      } else if (start.x !== target.x || start.y !== target.y) {
        moving.set(id, target);
        next.set(id, start);
      }
    }
    shown.current = next;
    if (moving.size === 0) return;

    const draw = (positions: ReadonlyMap<string, TeamPosition>) => {
      for (const [id, position] of positions) shown.current.set(id, position);
      moveCards(positions);
    };
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      draw(moving);
      return;
    }

    const startedAt = performance.now();
    let lastFrameAt = startedAt;
    let frame = 0;
    const step = (now: number) => {
      // A grab during a glide hands that card over to the pointer.
      if (heldId.current !== null) moving.delete(heldId.current);
      if (moving.size === 0) return;
      // When the map misses several frames, settle instead of extending the interruption.
      const t =
        now - lastFrameAt >= MAX_GLIDE_FRAME_MS
          ? 1
          : Math.min(1, (now - startedAt) / TEAM_CARD_MOTION_MS);
      lastFrameAt = now;
      draw(t === 1 ? moving : glidePositions(from, moving, t));
      if (t < 1) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [targets, moveCards]);

  return shown;
}
