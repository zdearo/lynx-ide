import { sidebarIconCopy as copy } from "@/ui-copy/sidebar-icons";

export const ICON_SIDE = 96;
export const ICON_ACCEPT = "image/png,image/jpeg,image/webp";
const MIME_TYPES = new Set(ICON_ACCEPT.split(","));
const MAX_INPUT_BYTES = 5 * 1024 * 1024;
const MAX_SIDE = 4096;

export function centeredSquare(width: number, height: number) {
  const side = Math.min(width, height);
  return { x: (width - side) / 2, y: (height - side) / 2, side };
}

export async function prepareSidebarIcon(file: File): Promise<string> {
  if (file.type && !MIME_TYPES.has(file.type)) throw new Error(copy.formats);
  if (file.size === 0) throw new Error(copy.imageError);
  if (file.size > MAX_INPUT_BYTES) throw new Error(copy.size);

  // Some file pickers do not report a MIME type. Inspect the header instead
  // of trusting a file extension or allowing the webview to decode SVG.
  const header = new Uint8Array(await file.slice(0, 12).arrayBuffer());
  const word = (start: number, end: number) =>
    String.fromCharCode(...header.slice(start, end));
  if (
    word(0, 8) !== "\x89PNG\r\n\x1a\n" &&
    !(header[0] === 0xff && header[1] === 0xd8 && header[2] === 0xff) &&
    !(word(0, 4) === "RIFF" && word(8, 12) === "WEBP")
  ) {
    throw new Error(copy.formats);
  }
  const bitmap = await createImageBitmap(file).catch(() => {
    throw new Error(copy.imageError);
  });
  try {
    if (Math.max(bitmap.width, bitmap.height) > MAX_SIDE)
      throw new Error(copy.size);
    const { x, y, side } = centeredSquare(bitmap.width, bitmap.height);
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = ICON_SIDE;
    const ctx = canvas.getContext("2d");
    if (!ctx || side <= 0) throw new Error(copy.imageError);
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(bitmap, x, y, side, side, 0, 0, ICON_SIDE, ICON_SIDE);
    const data = canvas.toDataURL("image/png");
    if (!data.startsWith("data:image/png;base64,"))
      throw new Error(copy.imageError);
    return data.slice("data:image/png;base64,".length);
  } finally {
    bitmap.close();
  }
}
