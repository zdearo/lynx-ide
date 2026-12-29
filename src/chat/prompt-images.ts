import type { PromptImage } from "@/bindings";

/** As the backend accepts. */
export const MAX_IMAGES = 4;
const MAX_BYTES = 5_000_000;

export const isImage = (file: File) =>
  /^image\/(png|jpeg|webp|gif)$/.test(file.type) && file.size <= MAX_BYTES;

export const imageUrl = ({ mime, data }: PromptImage) =>
  `data:${mime};base64,${data}`;

export function toPromptImage(file: File): Promise<PromptImage> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const [, data = ""] = String(reader.result).split(",");
      resolve({ mime: file.type, data });
    };
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}
