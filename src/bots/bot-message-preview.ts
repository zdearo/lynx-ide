import type { ChatMessage } from "@/bindings";
import { replyParts } from "@/bots/generated-ui/reply-blocks";
import { copy } from "@/ui-copy";

export function lastPreviewMessage(messages: readonly ChatMessage[]) {
  for (let i = messages.length - 1; i >= 0; i--) {
    const message = messages[i];
    if (message.author === "error") continue;
    if (message.text.trim() || message.image) return message;
  }
}

export function previewText({
  author,
  text,
  image,
}: Pick<ChatMessage, "author" | "text" | "image">): string {
  const prose =
    author === "bot"
      ? replyParts(text, "streaming")
          .flatMap((part) => (part.kind === "markdown" ? [part.text] : []))
          .join(" ")
      : text;
  return (
    prose.replace(/\s+/g, " ").trim() ||
    (image ? copy.bots.chat.imagePreview : copy.bots.sidebar.interactiveReply)
  );
}
