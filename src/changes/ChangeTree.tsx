import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

import type { ChangeEntry, ChangeSection } from "@/changes/change-sections";
import { indexesToDraw, windowRange } from "@/files/windowed-rows";

/** Matches h-7 on ChangeRow at the interface scale. The section headers and separators have their own heights. */
export const CHANGE_ROW_HEIGHT = 30;

/** Each tree has its own origin inside the panel's shared scroll box. */
export function ChangeTree({
  section,
  pinned,
  children,
}: {
  section: ChangeSection;
  pinned: number;
  children: (entry: ChangeEntry, position: number) => ReactNode;
}) {
  const tree = useRef<HTMLDivElement>(null);
  const total = section.entries.length;
  const [range, setRange] = useState({ start: 0, end: 0 });

  useLayoutEffect(() => {
    const list = tree.current!;
    const viewport = list.closest<HTMLElement>("[data-change-scroll]")!;
    const measure = () => {
      const top = viewport.scrollTop - list.offsetTop;
      const next = windowRange(
        {
          first: Math.floor(top / CHANGE_ROW_HEIGHT),
          count: Math.ceil(viewport.clientHeight / CHANGE_ROW_HEIGHT) + 1,
        },
        total,
      );
      setRange((previous) =>
        previous.start === next.start && previous.end === next.end
          ? previous
          : next,
      );
    };
    measure();
    viewport.addEventListener("scroll", measure, { passive: true });
    const observer = new ResizeObserver(measure);
    observer.observe(viewport);
    // Folding or staging in a preceding section moves this tree without resizing it.
    observer.observe(viewport.firstElementChild!);
    return () => {
      observer.disconnect();
      viewport.removeEventListener("scroll", measure);
    };
  }, [section, total]);

  return (
    <div
      ref={tree}
      id={`changes-${section.id}-list`}
      role="tree"
      aria-labelledby={`changes-${section.id}`}
      className="relative"
      style={{ height: total * CHANGE_ROW_HEIGHT }}
    >
      {indexesToDraw(
        { start: range.start, end: Math.min(total, range.end) },
        pinned,
      ).map((position) => children(section.entries[position], position))}
    </div>
  );
}
