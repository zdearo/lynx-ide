// Every pose of our own. The library's state definitions are experimental (open-bot-avatar is
// pinned to 0.5.2 for them): a change of its pose model is fixed here and nowhere else.
import {
  stateDefinition,
  type AvatarState,
  type AvatarStateDefinition,
  type Pose,
} from "open-bot-avatar";

import type { MoodSpec } from "@/bots/bot-face";

export type OwnState = "pondering" | "asking" | "failed" | "asleep" | "wink";

export const OWN_STATES: Record<OwnState, AvatarStateDefinition> = {
  // Thinking without giving the face up for dots: eyes up and roaming, head tilted.
  pondering: {
    id: "pondering",
    pose: ({ base, t, wave, reducedMotion }) => ({
      yaw: base.yaw + 0.3,
      pitch: base.pitch + 0.18,
      roll: -12 + 2 * wave(4.1),
      lift: reducedMotion ? 0 : -0.4 * (1 - Math.cos((2 * Math.PI * t) / 5.2)),
      gazeX: reducedMotion ? 0.7 : 0.7 * wave(3.6),
      gazeY: -1,
      squintL: 0.05,
      squintR: 0.6,
    }),
  },
  // Asking without the exclamation mark: faces the person, stretches up, hops and shakes.
  asking: {
    id: "asking",
    pose: ({ t, reducedMotion }) => {
      const phase = reducedMotion ? 1 : (t % 2.2) / 2.2;
      const hop = phase < 0.4 ? Math.sin((Math.PI * phase) / 0.4) : 0;
      return {
        yaw: 0,
        pitch: 0.04,
        roll: phase < 0.4 ? 8 * Math.sin((4 * Math.PI * phase) / 0.4) : 0,
        lift: -1.5 - 4 * hop,
        sx: 0.95 - 0.02 * hop,
        sy: 1.08 + 0.03 * hop,
      };
    },
  },
  failed: {
    id: "failed",
    pose: (ctx) => ({
      ...ctx.rest(),
      roll: 9,
      squintL: 0.6,
      squintR: 0.6,
      gazeY: 0.8,
    }),
  },
  asleep: {
    id: "asleep",
    pose: (ctx) => ({ ...ctx.rest(), roll: 6, blink: 1 }),
  },
  wink: { id: "wink", pose: (ctx) => ({ ...ctx.rest(), squintL: 1 }) },
};

const gaze = (value: number) => Math.min(1, Math.max(-1, value));

/** A state with a mood of the person's under it: the state's own eyes and motion stay on top. */
export function withMood(
  state: AvatarState | keyof typeof OWN_STATES,
  mood: MoodSpec,
): AvatarStateDefinition {
  const under =
    state in OWN_STATES
      ? OWN_STATES[state as OwnState]
      : stateDefinition(state as AvatarState);
  return {
    id: `${under.id}~${mood.id}`,
    startAge: under.startAge,
    pose(ctx): Partial<Pose> {
      const pose = { ...ctx.base, ...under.pose(ctx) };
      const shaped = pose.eyes.arc > 0 || pose.eyes.slit > 0;
      return {
        ...pose,
        roll: pose.roll + mood.tilt,
        yaw: pose.yaw + mood.turn,
        lift: pose.lift + mood.lift,
        sx: pose.sx * (1 + mood.flat / 2),
        sy: pose.sy * (1 - mood.flat),
        gazeX: gaze(pose.gazeX + mood.gazeX),
        gazeY: gaze(pose.gazeY + mood.gazeY),
        squintL: Math.max(pose.squintL, 1 - mood.openLeft),
        squintR: Math.max(pose.squintR, 1 - mood.openRight),
        eyes: shaped
          ? pose.eyes
          : { arc: mood.arc, slit: Math.min(mood.slit, 1 - mood.arc) },
      };
    },
  };
}
