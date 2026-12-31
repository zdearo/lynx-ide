// The only place that mounts the avatar library. Flat material only: never import
// `open-bot-avatar/materials/*`.
import {
  mountAvatar,
  type AvatarOptions,
  type MountedAvatar,
} from "open-bot-avatar/dom";
import { useEffect, useRef, useState } from "react";

import type { BotFace } from "@/bindings";
import {
  useAvatarLibraryStore,
  watchAvatarLibrary,
} from "@/bots/avatar-library-store";
import { OWN_STATES, withMood, type OwnState } from "@/bots/avatar-states";
import {
  faceLook,
  momentOf,
  SITUATION_LOOK,
  type AvatarLibrary,
  type BotSituation,
} from "@/bots/bot-face";
import { useBotsStore } from "@/bots/bots-store";
import { useMediaQuery } from "@/hooks/use-media-query";
import { cn } from "@/lib/utils";

const SIZES = {
  xs: "size-4",
  sm: "size-6",
  md: "size-8",
  lg: "size-10",
  xl: "size-12",
  preview: "size-24",
  stage: "size-36",
} as const;

/** Turns the resting face to the right by as much as the library turns it left. */
const RESTING_VIEW = { yaw: 0.6, pitch: 0 };

/** The library's `done` turns for a little under four seconds. */
const MOMENT_MS = { wink: 700, celebrate: 3900 } as const;

/** What the latest change of situation is still playing. */
function useMoment(seed: string, situation: BotSituation) {
  const [seen, setSeen] = useState({
    seed,
    situation,
    moment: null as ReturnType<typeof momentOf>,
    count: 0,
  });
  const [over, setOver] = useState(0);
  // A header reused for another bot has nothing to react to.
  if (seen.seed !== seed || seen.situation !== situation) {
    const moment =
      seen.seed === seed ? momentOf(seen.situation, situation) : null;
    setSeen({
      seed,
      situation,
      moment,
      count: moment ? seen.count + 1 : seen.count,
    });
  }
  useEffect(() => {
    if (!seen.moment) return;
    const timer = setTimeout(() => setOver(seen.count), MOMENT_MS[seen.moment]);
    return () => clearTimeout(timer);
  }, [seen.count, seen.moment]);
  return seen.count !== over ? seen.moment : null;
}

/** A bot's face. A seed that is a bot's id wears what the person picked for that bot. */
export function BotAvatar({
  name,
  seed = name,
  color,
  face,
  drafts,
  size = "sm",
  situation = "ready",
  follow = false,
  tile = false,
}: {
  name: string;
  seed?: string;
  color: string;
  /** Overrides the saved one, for a preview. */
  face?: BotFace | null;
  /** Entries being edited, standing in front of the saved ones. */
  drafts?: Partial<AvatarLibrary>;
  size?: keyof typeof SIZES;
  situation?: BotSituation;
  /** The eyes follow the pointer: for a preview or a large avatar only. */
  follow?: boolean;
  /** One of many in a grid: a still picture, drawn once. */
  tile?: boolean;
}) {
  const saved = useBotsStore(
    (state) => state.bots?.find((bot) => bot.id === seed)?.face,
  );
  const library = useAvatarLibraryStore((state) => state.library);
  useEffect(watchAvatarLibrary, []);
  const still = useMediaQuery("(prefers-reduced-motion: reduce)");
  const moment = useMoment(seed, situation);
  const look = faceLook(
    seed,
    color,
    face === undefined ? saved : face,
    drafts
      ? {
          shapes: { ...library.shapes, ...drafts.shapes },
          moods: { ...library.moods, ...drafts.moods },
          colors: { ...library.colors, ...drafts.colors },
        }
      : library,
  );
  const { state, mood, animate } = SITUATION_LOOK[situation];
  const following = follow && !still;
  const moving = !still && !tile && (animate || moment !== null || following);
  const shown = moment === "wink" && !still ? "wink" : state;
  // A situation with a mood of its own says so over the person's.
  const spec = mood || shown === "wink" ? null : look.spec;
  const specKey = spec ? JSON.stringify(spec) : "";
  const options: AvatarOptions = {
    definition: look.definition,
    color: look.color,
    eyeColor: look.eyes,
    state: spec
      ? withMood(shown, spec)
      : shown in OWN_STATES
        ? OWN_STATES[shown as OwnState]
        : (shown as "idle"),
    mood: shown === "wink" ? "neutral" : (mood ?? look.mood),
    followPointer: following,
    // The library rests turned left. A following avatar aims from that rest, so it is left alone.
    view: following ? undefined : RESTING_VIEW,
    // With nothing going on it is drawn once, holding still, and asks for no more frames.
    reducedMotion: !moving,
    still: tile,
    label: "",
  };

  const host = useRef<HTMLSpanElement>(null);
  const avatar = useRef<MountedAvatar>(null);
  const latest = useRef(options);
  useEffect(() => {
    latest.current = options;
  });
  useEffect(() => {
    const mounted = mountAvatar(host.current!, latest.current);
    avatar.current = mounted;
    return () => mounted.destroy();
  }, []);
  useEffect(() => {
    avatar.current?.update(latest.current);
  }, [
    options.definition,
    options.color,
    options.eyeColor,
    shown,
    specKey,
    options.mood,
    following,
    moving,
  ]);

  return (
    <span
      aria-hidden="true"
      data-bot-situation={situation}
      data-bot-animating={moving || undefined}
      className={cn("relative inline-block shrink-0", SIZES[size])}
    >
      <span
        ref={host}
        className={cn(
          "block size-full",
          look.rim && "drop-shadow-[0_0_1px_var(--foreground)]",
        )}
      />
    </span>
  );
}
