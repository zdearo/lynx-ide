import { useChatStore } from "@/chat/chat-store";

/** The private conversation to show over `subject`, if one was opened from it. */
export function usePrivateChat(subject: string) {
  const open = useChatStore((state) => state.privateChat);
  if (!open || !subject) return undefined;
  const over = open.over.endsWith(":")
    ? subject.startsWith(open.over)
    : subject === open.over;
  return over ? open.pair : undefined;
}
