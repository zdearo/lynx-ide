import type { EmulatorSession } from "@/emulator/emulator-api";

/** The size the device's screen is drawn at, turned with the device. */
export function emulatorVisualSize(
  session: Pick<EmulatorSession, "width" | "height" | "rotation">,
  fallback = { width: 1080, height: 2400 },
) {
  const baseWidth =
    session.width !== null && session.width > 0
      ? session.width
      : fallback.width;
  const baseHeight =
    session.height !== null && session.height > 0
      ? session.height
      : fallback.height;
  const quarterTurn = session.rotation === 90 || session.rotation === 270;
  // Device width/height may already be in the rotated orientation; only swap a portrait pair once.
  if (quarterTurn && baseWidth < baseHeight) {
    return { width: baseHeight, height: baseWidth };
  }
  return { width: baseWidth, height: baseHeight };
}
