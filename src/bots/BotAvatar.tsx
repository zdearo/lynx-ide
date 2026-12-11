import { BloubBot, type ShapeId } from "@norbert_bodziony/bloub";
import { createComponent, render } from "@solidjs/web";
import { useEffect, useRef } from "react";

import { cn } from "@/lib/utils";

const SIZES = {
  xs: "size-4",
  sm: "size-6",
  md: "size-8",
  lg: "size-10",
} as const;

const SHAPES: readonly ShapeId[] = [
  "galet",
  "capsule",
  "triangle",
  "nuage",
  "pentagone",
];
const COLORS: Readonly<Partial<Record<string, string>>> = {
  rose: "#dc5881",
  sky: "#3686c4",
  indigo: "#6e6cc8",
  violet: "#9862bb",
  amber: "#b67421",
  green: "#39885f",
  teal: "#288c82",
  graphite: "#617083",
};

function shapeFor(seed: string): ShapeId {
  let hash = 0;
  for (const character of seed) {
    hash = Math.imul(hash, 31) + (character.codePointAt(0) ?? 0);
  }
  return SHAPES[(hash >>> 0) % SHAPES.length];
}

/** A bot's face is generated locally and stays the same when the bot is renamed. */
export function BotAvatar({
  name,
  seed = name,
  color,
  size = "sm",
  working = false,
}: {
  name: string;
  seed?: string;
  color: string;
  size?: keyof typeof SIZES;
  working?: boolean;
}) {
  const host = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    return render(
      () =>
        createComponent(BloubBot, {
          shape: shapeFor(seed),
          color: COLORS[color] ?? "#617083",
          state: "idle",
          frozenAt: 0,
          fps: 30,
          ariaLabel: "",
          class: "block size-full",
        }),
      element,
    );
  }, [seed, color]);

  return (
    <span
      aria-hidden="true"
      className={cn("relative inline-block shrink-0", SIZES[size])}
    >
      <span ref={host} className="block size-full" />
      {working && (
        <span
          data-bot-avatar-working
          className="pointer-events-none absolute -right-0.5 bottom-0.5 flex items-center gap-0.5 rounded-sm bg-sidebar p-0.5 ring-1 ring-sidebar-border"
        >
          {[0, 140, 280].map((delay) => (
            <span
              key={delay}
              className="size-0.75 rounded-full bg-sidebar-foreground motion-safe:animate-bot-working-dot"
              style={{ animationDelay: `${delay}ms` }}
            />
          ))}
        </span>
      )}
    </span>
  );
}
