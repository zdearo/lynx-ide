import type { ChatMessage } from "@/bindings";

export function lastPreviewMessage(messages: readonly ChatMessage[]) {
  for (let i = messages.length - 1; i >= 0; i--) {
    const message = messages[i];
    if (message.author === "error") continue;
    if (message.text.trim() || message.image) return message;
  }
}

export function previewText(text: string): string {
  return text.replace(/\s+/g, " ").trim();
}
