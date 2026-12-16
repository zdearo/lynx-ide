export interface ScreenRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The largest rectangle of `frame` aspect that fits the container, centred. */
export function emulatorScreenRect(
  containerWidth: number,
  containerHeight: number,
  frameWidth: number,
  frameHeight: number,
): ScreenRect {
  if (
    containerWidth <= 0 ||
    containerHeight <= 0 ||
    frameWidth <= 0 ||
    frameHeight <= 0
  ) {
    return { x: 0, y: 0, width: 0, height: 0 };
  }
  const scale = Math.min(
    containerWidth / frameWidth,
    containerHeight / frameHeight,
  );
  const width = frameWidth * scale;
  const height = frameHeight * scale;
  return {
    x: (containerWidth - width) / 2,
    y: (containerHeight - height) / 2,
    width,
    height,
  };
}

/** A CSS value moved onto the nearest physical pixel boundary. */
export function snapToPhysicalPixel(value: number, pixelRatio: number): number {
  if (!Number.isFinite(pixelRatio) || pixelRatio <= 0) return value;
  return Math.round(value * pixelRatio) / pixelRatio;
}
