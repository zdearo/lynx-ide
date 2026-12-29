import type { DragEvent, KeyboardEvent } from "react";

import {
  movedTo,
  useSidebarViewStore,
  type Ordered,
} from "./sidebar-view-store";

/** Which kind is being dragged, so a session is never dropped on a project. */
const TYPE = (kind: Ordered) => `application/x-lynx-${kind}`;

/**
 * Drag, or Alt+arrows, to reorder a row. `ids` is every item of the kind as listed now, so what is
 * off screen keeps its place. Nothing while the list sorts itself.
 */
export function useReorder(kind: Ordered) {
  const manual = useSidebarViewStore((state) => state.sort === "manual");

  return (id: string, ids: () => string[], shown: readonly string[]) => {
    if (!manual) return {};
    const move = (moved: string, target: string) => {
      const { order, set } = useSidebarViewStore.getState();
      set({
        order: { ...order, [kind]: movedTo(ids(), moved, target) },
      });
    };
    return {
      draggable: true,
      onDragStart: (event: DragEvent) => {
        event.dataTransfer.setData(TYPE(kind), id);
        event.dataTransfer.effectAllowed = "move";
      },
      onDragOver: (event: DragEvent) => {
        if (event.dataTransfer.types.includes(TYPE(kind)))
          event.preventDefault();
      },
      onDrop: (event: DragEvent) => {
        const moved = event.dataTransfer.getData(TYPE(kind));
        if (!moved || moved === id) return;
        event.preventDefault();
        move(moved, id);
      },
      onKeyDown: (event: KeyboardEvent) => {
        if (!event.altKey) return;
        const step =
          event.key === "ArrowUp" ? -1 : event.key === "ArrowDown" ? 1 : 0;
        const target = shown[shown.indexOf(id) + step];
        if (step === 0 || target === undefined) return;
        event.preventDefault();
        event.stopPropagation();
        move(id, target);
      },
    };
  };
}
