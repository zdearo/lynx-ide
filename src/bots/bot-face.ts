/**
 * What a bot's avatar looks like and which state shows where the bot stands.
 * Pure: `BotAvatar` is what draws it.
 */
import {
  validateAvatar,
  type AvatarDefinition,
  type AvatarMood,
  type AvatarState,
} from "open-bot-avatar";

import type { BotFace, BotWorkStatus } from "@/bindings";
import type { OwnState } from "@/bots/avatar-states";
import type { BotStatus } from "@/bots/bot-status";
import shapes from "@/bots/lynx-shapes.json";

/** Lynx's own shapes: eight classic ones, then those about the tool. Four of the latter come from the
 *  gallery of open-bot-avatar (MIT). */
export const FACE_SHAPES = shapes as readonly AvatarDefinition[];
/** How many of them, from the start, are the classic ones. */
export const CLASSIC_SHAPES = 8;
/** The colours a bot can be saved with, then those only the avatar can wear. */
export const FACE_COLORS = [
  { id: "rose", hex: "#dc5881" },
  { id: "sky", hex: "#3686c4" },
  { id: "indigo", hex: "#6e6cc8" },
  { id: "violet", hex: "#9862bb" },
  { id: "amber", hex: "#b67421" },
  { id: "green", hex: "#39885f" },
  { id: "teal", hex: "#288c82" },
  { id: "graphite", hex: "#617083" },
  { id: "red", hex: "#c94a4a" },
  { id: "orange", hex: "#e8702a" },
  { id: "ink", hex: "#2b2b30" },
  { id: "cream", hex: "#e9e1cf" },
] as const;
export interface MoodSpec {
  version: 1;
  id: string;
  name: string;
  /** How much the eyes are happy arcs, or flat slits. */
  arc: number;
  slit: number;
  openLeft: number;
  openRight: number;
  gazeX: number;
  gazeY: number;
  tilt: number;
  turn: number;
  lift: number;
  flat: number;
}

export interface ColorSpec {
  version: 1;
  id: string;
  name: string;
  hex: string;
}

/** The bounds of each number of a mood. The backend's rules are the same. */
export const MOOD_RANGES = {
  openLeft: [0, 1],
  openRight: [0, 1],
  arc: [0, 1],
  slit: [0, 1],
  gazeX: [-1, 1],
  gazeY: [-1, 1],
  tilt: [-20, 20],
  turn: [-0.6, 0.6],
  lift: [-6, 6],
  flat: [-0.2, 0.3],
} as const;

export type MoodField = keyof typeof MOOD_RANGES;

export const NEUTRAL_MOOD: MoodSpec = {
  version: 1,
  id: "mood",
  name: "",
  arc: 0,
  slit: 0,
  openLeft: 1,
  openRight: 1,
  gazeX: 0,
  gazeY: 0,
  tilt: 0,
  turn: 0,
  lift: 0,
  flat: 0,
};

const preset = (
  id: string,
  name: string,
  values: Partial<Record<MoodField, number>>,
): MoodSpec => ({ ...NEUTRAL_MOOD, id, name, ...values });

/** Built in beside the library's `neutral` and `happy`, and where a mood of one's own starts. */
export const PRESET_MOODS: readonly MoodSpec[] = [
  preset("sleepy", "Sleepy", {
    openLeft: 0.25,
    openRight: 0.25,
    gazeY: 0.5,
    tilt: 8,
    flat: 0.08,
  }),
  preset("surprised", "Surprised", {
    gazeY: -0.2,
    lift: -3,
    flat: -0.12,
    turn: 0.3,
  }),
  preset("suspicious", "Suspicious", {
    slit: 0.55,
    openRight: 0.6,
    gazeX: 0.9,
    turn: -0.2,
  }),
  preset("curious", "Curious", {
    openRight: 0.65,
    gazeX: 0.5,
    gazeY: -0.5,
    tilt: -14,
    turn: 0.25,
  }),
  preset("proud", "Proud", {
    arc: 0.6,
    gazeY: -0.4,
    tilt: -4,
    lift: -2,
    flat: -0.08,
  }),
  preset("grumpy", "Grumpy", {
    slit: 0.85,
    gazeY: 0.3,
    tilt: 5,
    flat: 0.14,
  }),
];

export const BASE_MOODS = ["neutral", "happy"] as const;

export interface AvatarLibrary {
  shapes: Readonly<Record<string, AvatarDefinition | undefined>>;
  moods: Readonly<Record<string, MoodSpec | undefined>>;
  colors: Readonly<Record<string, ColorSpec | undefined>>;
}

export const EMPTY_LIBRARY: AvatarLibrary = {
  shapes: {},
  moods: {},
  colors: {},
};

export const FACE_EYES = [
  { id: "dark", hex: "#151515" },
  { id: "light", hex: "#f9f9f9" },
] as const;
export const EMPTY_FACE: BotFace = {
  shape: null,
  color: null,
  mood: null,
  eyes: null,
  kept: null,
};

/** How a face names an entry of the library. */
export const customRef = (id: string) => `custom:${id}`;
const customId = (choice: string | null | undefined) =>
  choice?.startsWith("custom:") ? choice.slice("custom:".length) : undefined;

const MAX_SHAPE = 8000;

/**
 * A shape from text nobody vouched for: a file, or an agent's answer with talk around the JSON.
 * Only what the library's contract allows comes out.
 */
export function readShape(
  text: string,
): { ok: true; value: AvatarDefinition } | { ok: false; errors: string[] } {
  const json = text.slice(text.indexOf("{"), text.lastIndexOf("}") + 1);
  if (!json || json.length > MAX_SHAPE)
    return { ok: false, errors: ["no shape of at most 8000 characters"] };
  try {
    return validateAvatar(JSON.parse(json));
  } catch (error) {
    return { ok: false, errors: [String(error)] };
  }
}

const NAME = /^[^<>\p{Cc}]{1,40}$/u;
const SLUG = /^[a-z0-9](?:[a-z0-9-]{0,38}[a-z0-9])?$/;

function readEntry(text: string): Record<string, unknown> | null {
  try {
    const json = text.slice(text.indexOf("{"), text.lastIndexOf("}") + 1);
    if (json.length > MAX_SHAPE) return null;
    const value = JSON.parse(json) as Record<string, unknown>;
    return value.version === 1 &&
      typeof value.id === "string" &&
      SLUG.test(value.id) &&
      typeof value.name === "string" &&
      NAME.test(value.name)
      ? value
      : null;
  } catch {
    return null;
  }
}

/** A mood from untrusted text: every number present and within its bounds. */
export function readMood(text: string): MoodSpec | null {
  const value = readEntry(text);
  if (!value) return null;
  const mood: Record<string, unknown> = {
    version: 1,
    id: value.id,
    name: value.name,
  };
  for (const [field, [min, max]] of Object.entries(MOOD_RANGES)) {
    const number = value[field];
    if (typeof number !== "number" || !(number >= min && number <= max))
      return null;
    mood[field] = number;
  }
  return mood as unknown as MoodSpec;
}

export function readColor(text: string): ColorSpec | null {
  const value = readEntry(text);
  if (!value || !/^#[0-9a-f]{6}$/i.test(String(value.hex))) return null;
  return {
    version: 1,
    id: value.id as string,
    name: value.name as string,
    hex: String(value.hex).toLowerCase(),
  };
}

// A carried definition is parsed once: the same text gives the same object to the avatar.
const carried = new Map<string, unknown>();

function fromKept<T extends { id: string }>(
  id: string,
  text: string | null | undefined,
  read: (text: string) => T | null,
): T | undefined {
  if (!text) return undefined;
  if (!carried.has(text)) carried.set(text, read(text));
  const value = carried.get(text) as T | null;
  return value?.id === id ? value : undefined;
}

const shapeOf = (text: string) => {
  const read = readShape(text);
  return read.ok ? read.value : null;
};

// An untouched bot keeps one of these, by its id; the others have to be picked.
const DERIVED_SHAPES = FACE_SHAPES.slice(0, CLASSIC_SHAPES).map(
  (shape) => shape.id,
);

export function derivedShape(seed: string): string {
  let hash = 0;
  for (const character of seed) {
    hash = Math.imul(hash, 31) + (character.codePointAt(0) ?? 0);
  }
  return DERIVED_SHAPES[(hash >>> 0) % DERIVED_SHAPES.length]!;
}

export function savedHex(color: string): string {
  return FACE_COLORS.find((option) => option.id === color)?.hex ?? "#617083";
}

/** WCAG relative luminance of `#rrggbb`. */
function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((at) => {
    const c = parseInt(hex.slice(at, at + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
}

/** A body this close to the app's darkest or lightest surface needs a rim. */
export function needsRim(hex: string): boolean {
  const light = luminance(hex) + 0.05;
  return light / 0.053 < 1.8 || 1.05 / light < 1.35;
}

/**
 * `color` is the one saved with the bot; `face` holds what the person picked over it, and
 * `library` the custom looks of this computer. A custom one missing here is read from what the
 * face carries; what is unknown or gone falls back to the default.
 */
export function faceLook(
  seed: string,
  color: string,
  face?: BotFace | null,
  library: AvatarLibrary = EMPTY_LIBRARY,
) {
  const custom = <T extends { id: string }>(
    choice: string | null | undefined,
    entries: Readonly<Record<string, T | undefined>>,
    kept: string | null | undefined,
    read: (text: string) => T | null,
  ) => {
    const id = customId(choice);
    return id ? (entries[id] ?? fromKept(id, kept, read)) : undefined;
  };
  const shape = custom(face?.shape, library.shapes, face?.kept?.shape, shapeOf);
  const definition =
    shape ??
    FACE_SHAPES.find((option) => option.id === face?.shape) ??
    FACE_SHAPES.find((option) => option.id === derivedShape(seed))!;
  const own = custom(face?.color, library.colors, face?.kept?.color, readColor);
  const preset = FACE_COLORS.find((option) => option.id === face?.color);
  const colorId = own ? face!.color! : (preset?.id ?? color);
  const hex = own?.hex ?? preset?.hex ?? savedHex(color);
  const ownMood = custom(face?.mood, library.moods, face?.kept?.mood, readMood);
  const spec = ownMood ?? PRESET_MOODS.find((item) => item.id === face?.mood);
  const eyes =
    FACE_EYES.find((option) => option.id === face?.eyes) ??
    FACE_EYES[luminance(hex) < 0.04 ? 1 : 0];
  return {
    definition,
    shape: shape ? face!.shape! : definition.id,
    color: hex,
    colorId,
    /** The library's mood; a custom or preset one is in `spec`, under neutral. */
    mood: (face?.mood === "happy" ? "happy" : "neutral") as AvatarMood,
    spec: spec ?? null,
    moodId: spec ? face!.mood! : face?.mood === "happy" ? "happy" : "neutral",
    eyes: eyes.hex,
    eyesId: eyes.id,
    rim: needsRim(hex),
  };
}

export type BotSituation =
  | "needsYou"
  | "tool"
  | "thinking"
  | "waiting"
  | "failed"
  | "unseen"
  | "ready"
  | "asleep";

/**
 * The state for each situation: the library's, except where it would swap the face for a mark
 * (`thinking`, `blocked`) or has none (`failed`, `asleep`). `animate` is for something going on; the others are one still pose. `mood` stands in for
 * the person's while it lasts.
 */
export const SITUATION_LOOK: Readonly<
  Record<
    BotSituation,
    {
      state: Exclude<AvatarState, "thinking" | "blocked"> | OwnState;
      mood?: AvatarMood;
      animate?: boolean;
    }
  >
> = {
  needsYou: { state: "asking", animate: true },
  tool: { state: "working", animate: true },
  thinking: { state: "pondering", animate: true },
  waiting: { state: "waiting", animate: true },
  failed: { state: "failed", mood: "neutral" },
  unseen: { state: "done", mood: "happy" },
  ready: { state: "idle" },
  asleep: { state: "asleep", mood: "neutral" },
};

/** Quiet for this long, a bot dozes off. */
export const ASLEEP_AFTER_MS = 12 * 60 * 60 * 1000;

export function botSituation({
  status,
  tool = false,
  unseen = false,
  quietFor = 0,
}: {
  status: BotStatus;
  /** A tool is running in one of its turns. */
  tool?: boolean;
  /** A turn ended that the person has not looked at. */
  unseen?: boolean;
  /** Milliseconds since it last said or heard anything. */
  quietFor?: number;
}): BotSituation {
  if (status === "needsYou" || status === "failed") return status;
  if (status === "working") return tool ? "tool" : "thinking";
  if (status === "waiting") return "waiting";
  if (unseen) return "unseen";
  return quietFor >= ASLEEP_AFTER_MS ? "asleep" : "ready";
}

export function workerSituation(status: BotWorkStatus): BotSituation {
  switch (status) {
    case "needsYou":
    case "failed":
      return status;
    case "working":
      return "thinking";
    case "waiting":
      return "waiting";
    case "turnEnded":
      return "unseen";
    case "disconnected":
    case "unknown":
      return "asleep";
    default:
      return "ready";
  }
}

const BUSY: ReadonlySet<BotSituation> = new Set([
  "thinking",
  "tool",
  "waiting",
]);

/**
 * What a change of situation plays once: a celebration for an answer nobody has seen yet, or a
 * blink when a bot picks a message up and when it is done with it.
 */
export function momentOf(
  before: BotSituation,
  after: BotSituation,
): "celebrate" | "wink" | null {
  if (before === after) return null;
  if (after === "unseen") return "celebrate";
  if (before === "needsYou" || after === "needsYou" || after === "failed")
    return null;
  return BUSY.has(before) !== BUSY.has(after) ? "wink" : null;
}
