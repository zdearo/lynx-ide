import { isAsking, type Transcript } from "@/chat/chat-transcript";

export type BotStatus = "needsYou" | "working" | "waiting" | "failed" | "ready";

/**
 * Where a bot stands across some of its conversations: what waits for the person first, then what
 * still runs, its own turn or command before a worker's.
 */
export function botStatus(
  chats: readonly string[],
  transcripts: Readonly<Record<string, Transcript | undefined>>,
  workers: Readonly<Record<string, { parent: string } | undefined>>,
  { pending = 0, commands = 0 } = {},
): BotStatus {
  const own = chats.map((chat) => transcripts[chat]);
  const theirs = Object.entries(workers)
    .filter(([, worker]) => worker && chats.includes(worker.parent))
    .map(([session]) => transcripts[session]);
  if (
    pending > 0 ||
    [...own, ...theirs].some((entry) => entry?.items.some(isAsking))
  )
    return "needsYou";
  if (commands > 0 || own.some((entry) => entry?.busy)) return "working";
  if (
    theirs.some((entry) => entry?.busy) ||
    own.some((entry) => entry?.background?.length)
  )
    return "waiting";
  return own.some((entry) => entry?.items.at(-1)?.kind === "error")
    ? "failed"
    : "ready";
}
