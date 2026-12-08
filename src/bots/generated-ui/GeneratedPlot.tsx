import {
  createContext,
  useContext,
  useId,
  useState,
  type ReactNode,
} from "react";

import type { PropsOf } from "@/bots/generated-ui/catalog";

type Detail = NonNullable<PropsOf<"Rect">["detail"]>;
type Point = Detail & { id: string };

const PlotContext = createContext<{
  pinned: Point | null;
  setHovered: (point: Point | null) => void;
  setFocused: (point: Point | null) => void;
  togglePinned: (point: Point) => void;
  clearPinned: () => void;
} | null>(null);

export function GeneratedPlot({
  label,
  width,
  height,
  children,
}: PropsOf<"Svg"> & { children: ReactNode }) {
  const caption = useId();
  const [hovered, setHovered] = useState<Point | null>(null);
  const [focused, setFocused] = useState<Point | null>(null);
  const [pinned, setPinned] = useState<Point | null>(null);
  const detail = hovered ?? focused ?? pinned;

  return (
    <figure className="my-1 w-full max-w-xl overflow-hidden rounded-lg border border-border/70 bg-card">
      <figcaption
        id={caption}
        className="border-b border-border/60 px-3 py-2.5 text-ui font-medium"
      >
        {label}
      </figcaption>
      <PlotContext.Provider
        value={{
          pinned,
          setHovered,
          setFocused,
          togglePinned: (point) =>
            setPinned((current) => (current?.id === point.id ? null : point)),
          clearPinned: () => setPinned(null),
        }}
      >
        <div className="px-3 pt-3">
          <svg
            role="group"
            aria-labelledby={caption}
            viewBox={`0 0 ${width} ${height}`}
            className="block max-h-56 w-full"
          >
            {children}
          </svg>
        </div>
      </PlotContext.Provider>
      <div className="min-h-8 px-3 pb-2 text-meta text-muted-foreground">
        {detail && (
          <span className="inline-flex items-baseline gap-2 rounded-sm bg-muted px-2 py-1">
            {detail.label}
            <strong className="font-medium tabular-nums text-foreground">
              {detail.value}
            </strong>
          </span>
        )}
      </div>
    </figure>
  );
}

/** Optional inspection for one mark. It only changes the plot's local selection. */
export function PlotMark({
  detail,
  children,
}: {
  detail?: Detail;
  children: ReactNode;
}) {
  const plot = useContext(PlotContext);
  const id = useId();
  if (!detail || !plot) return children;
  const point = { ...detail, id };
  const pinned = plot.pinned?.id === id;

  return (
    <g
      role="button"
      tabIndex={0}
      aria-label={`${detail.label}: ${detail.value}`}
      aria-pressed={pinned}
      className="cursor-pointer outline-none hover:brightness-110 focus-visible:[&>*]:stroke-foreground aria-pressed:[&>*]:stroke-foreground [&>*]:stroke-1 [&>*]:[vector-effect:non-scaling-stroke]"
      onPointerEnter={() => plot.setHovered(point)}
      onPointerLeave={() => plot.setHovered(null)}
      onFocus={() => plot.setFocused(point)}
      onBlur={() => plot.setFocused(null)}
      onClick={() => plot.togglePinned(point)}
      onKeyDown={(event) => {
        if (event.key === "Escape") plot.clearPinned();
        if (event.key !== "Enter" && event.key !== " ") return;
        event.preventDefault();
        plot.togglePinned(point);
      }}
    >
      {children}
    </g>
  );
}
