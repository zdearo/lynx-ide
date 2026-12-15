import type { SurfaceFrame } from "./surface-types";

const HEADER_BYTES = 12;
const MAX_DIMENSION = 16_384;

/** Returns the bytes of a binary IPC response, or null when there is no payload. */
export function responseBytes(response: unknown): Uint8Array | null {
  if (response === null || response === undefined) return null;
  if (response instanceof ArrayBuffer) return new Uint8Array(response);
  if (ArrayBuffer.isView(response)) {
    return new Uint8Array(
      response.buffer,
      response.byteOffset,
      response.byteLength,
    );
  }
  if (Array.isArray(response)) {
    if (response.length === 0) return null;
    return Uint8Array.from(response as number[]);
  }
  return null;
}

/**
 * Reads a frame header (little-endian u32 sequence, width and height) followed by RGBA pixels.
 * Zero bytes mean no new frame; malformed or truncated payloads are ignored.
 */
export function decodeSurfaceFrame(bytes: Uint8Array): SurfaceFrame | null {
  if (bytes.byteLength === 0 || bytes.byteLength < HEADER_BYTES) return null;
  const header = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const sequence = header.getUint32(0, true);
  const width = header.getUint32(4, true);
  const height = header.getUint32(8, true);
  if (
    width === 0 ||
    height === 0 ||
    width > MAX_DIMENSION ||
    height > MAX_DIMENSION
  ) {
    return null;
  }
  const pixelBytes = width * height * 4;
  if (!Number.isSafeInteger(pixelBytes)) return null;
  const expected = HEADER_BYTES + pixelBytes;
  if (bytes.byteLength < expected) return null;
  return {
    sequence,
    width,
    height,
    pixels: bytes.subarray(HEADER_BYTES, expected),
  };
}
