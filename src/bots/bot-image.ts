import type { ImageUpload } from "@/bindings";
import { copy } from "@/ui-copy";

const MAX_SOURCE_BYTES = 12 * 1024 * 1024;
const MAX_IMAGE_BYTES = 4 * 1024 * 1024;
const MAX_SIDE = 2048;
export const IMAGE_TYPES = ["image/png", "image/jpeg", "image/webp"];
const text = copy.bots.chat;

/** Keep the upload bounded, strip metadata, and do not read a path or remote URL. */
export async function prepareBotImage(file: File): Promise<{
  name: string;
  blob: Blob;
}> {
  if (!IMAGE_TYPES.includes(file.type)) throw new Error(text.imageFormats);
  if (file.size === 0 || file.size > MAX_SOURCE_BYTES)
    throw new Error(text.imageInputSize);
  const bitmap = await createImageBitmap(file);
  try {
    const canvas = document.createElement("canvas");
    const scale = Math.min(1, MAX_SIDE / Math.max(bitmap.width, bitmap.height));
    canvas.width = Math.max(1, Math.round(bitmap.width * scale));
    canvas.height = Math.max(1, Math.round(bitmap.height * scale));
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error(text.imageReadFailed);
    for (let tries = 0; tries < 4; tries++) {
      ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
      const blob = await new Promise<Blob>((resolve, reject) =>
        canvas.toBlob(
          (image) =>
            image ? resolve(image) : reject(new Error(text.imageReadFailed)),
          "image/png",
        ),
      );
      if (blob.size <= MAX_IMAGE_BYTES) return { name: file.name, blob };
      canvas.width = Math.max(1, Math.floor(canvas.width * 0.72));
      canvas.height = Math.max(1, Math.floor(canvas.height * 0.72));
    }
    throw new Error(text.imageInputSize);
  } finally {
    bitmap.close();
  }
}

export async function encodeBotImage(
  image: Awaited<ReturnType<typeof prepareBotImage>>,
): Promise<ImageUpload> {
  const data = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error(text.imageReadFailed));
    reader.onload = () => {
      if (typeof reader.result !== "string") {
        reject(new Error(text.imageReadFailed));
        return;
      }
      resolve(reader.result.slice(reader.result.indexOf(",") + 1));
    };
    reader.readAsDataURL(image.blob);
  });
  // The app stores normalized PNG, even when the file selected originally was JPEG or WebP.
  return { name: image.name.replace(/\.(?:jpe?g|webp)$/i, ".png"), data };
}

export function localPng(data: string): Blob {
  if (data.length > Math.ceil(MAX_IMAGE_BYTES / 3) * 4)
    throw new Error(text.imageReadFailed);
  const binary = atob(data);
  if (
    binary.length > MAX_IMAGE_BYTES ||
    !binary.startsWith("\x89PNG\r\n\x1a\n")
  )
    throw new Error(text.imageReadFailed);
  const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0));
  return new Blob([bytes], { type: "image/png" });
}
