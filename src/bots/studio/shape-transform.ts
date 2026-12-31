/**
 * Stretches and mirrors a body path around the middle of the 100×100 box. Every command comes out
 * absolute, as M L C Q A Z; the caller still validates the result.
 */
import type { AvatarDefinition } from "open-bot-avatar";

const COUNT: Record<string, number> = {
  M: 2,
  L: 2,
  H: 1,
  V: 1,
  C: 6,
  S: 4,
  Q: 4,
  T: 2,
  A: 7,
  Z: 0,
};

const round = (n: number) => Math.round(n * 100) / 100;

/** The radii and rotation of an ellipse under `diag(sx, sy)`. */
function ellipse(
  rx: number,
  ry: number,
  degrees: number,
  sx: number,
  sy: number,
) {
  const angle = (degrees * Math.PI) / 180;
  const a = sx * Math.cos(angle) * rx;
  const b = -sx * Math.sin(angle) * ry;
  const c = sy * Math.sin(angle) * rx;
  const d = sy * Math.cos(angle) * ry;
  const sum = Math.hypot(a + d, c - b) / 2;
  const difference = Math.hypot(a - d, c + b) / 2;
  const turn = (Math.atan2(c - b, a + d) + Math.atan2(c + b, a - d)) / 2;
  // A circle has no rotation, and the angles above say nothing about one.
  const degreesOut =
    Math.min(sum, difference) < 1e-9 ? 0 : (turn * 180) / Math.PI;
  return [sum + difference, Math.abs(sum - difference), degreesOut];
}

export function transformPath(path: string, sx: number, sy: number): string {
  const tokens = path.match(
    /[a-z]|[+-]?(?:\d*\.\d+|\d+\.?)(?:e[+-]?\d+)?/gi,
  ) ?? [""];
  const x = (value: number) => round(50 + (value - 50) * sx);
  const y = (value: number) => round(50 + (value - 50) * sy);
  let out = "";
  let command = "";
  let at: [number, number] = [0, 0];
  let start: [number, number] = [0, 0];
  // The last control point of a cubic and of a quadratic, for S and T.
  let cubic: [number, number] | null = null;
  let quadratic: [number, number] | null = null;
  for (let i = 0; i < tokens.length;) {
    if (/[a-z]/i.test(tokens[i]!)) command = tokens[i++]!;
    const upper = command.toUpperCase();
    if (upper === "Z") {
      out += "Z";
      at = start;
      cubic = quadratic = null;
      continue;
    }
    const values = tokens.slice(i, i + (COUNT[upper] ?? 0)).map(Number);
    if (!values.length || values.length < COUNT[upper]!) return "";
    i += values.length;
    const [ox, oy] = command === upper ? [0, 0] : at;
    const pair = (n: number): [number, number] => [
      values[n]! + ox,
      values[n + 1]! + oy,
    ];
    const mirrored = (last: [number, number] | null): [number, number] =>
      last ? [2 * at[0] - last[0], 2 * at[1] - last[1]] : at;
    const write = (letter: string, ...points: [number, number][]) => {
      out += letter + points.map(([px, py]) => `${x(px)} ${y(py)}`).join(" ");
    };
    let nextCubic: [number, number] | null = null;
    let nextQuadratic: [number, number] | null = null;
    if (upper === "M") {
      at = start = pair(0);
      write("M", at);
      command = command === upper ? "L" : "l";
    } else if (upper === "L" || upper === "H" || upper === "V") {
      at =
        upper === "L"
          ? pair(0)
          : upper === "H"
            ? [values[0]! + ox, at[1]]
            : [at[0], values[0]! + oy];
      write("L", at);
    } else if (upper === "C" || upper === "S") {
      const first = upper === "C" ? pair(0) : mirrored(cubic);
      const second = pair(upper === "C" ? 2 : 0);
      at = pair(upper === "C" ? 4 : 2);
      nextCubic = second;
      write("C", first, second, at);
    } else if (upper === "Q" || upper === "T") {
      const control: [number, number] =
        upper === "Q" ? pair(0) : mirrored(quadratic);
      at = pair(upper === "Q" ? 2 : 0);
      nextQuadratic = control;
      write("Q", control, at);
    } else {
      const [rx, ry, turn] = ellipse(
        values[0]!,
        values[1]!,
        values[2]!,
        sx,
        sy,
      );
      at = pair(5);
      // Mirroring one axis turns the arc the other way round.
      const sweep = sx * sy < 0 ? 1 - values[4]! : values[4]!;
      out += `A${round(rx!)} ${round(ry!)} ${round(turn!)} ${values[3]} ${sweep} ${x(at[0])} ${y(at[1])}`;
    }
    cubic = nextCubic;
    quadratic = nextQuadratic;
  }
  return out;
}

/** The body stretched by these factors (negative mirrors), with the eyes going along. */
export function stretchShape(
  shape: AvatarDefinition,
  sx: number,
  sy: number,
): AvatarDefinition {
  return {
    ...shape,
    body: { path: transformPath(shape.body.path, sx, sy) },
    eyes: {
      x: round(50 + (shape.eyes.x - 50) * sx),
      y: round(50 + (shape.eyes.y - 50) * sy),
      spacing: round(shape.eyes.spacing * Math.abs(sx)),
      ...(shape.eyes.tilt !== undefined && { tilt: shape.eyes.tilt }),
      scale: shape.eyes.scale,
    },
  };
}
