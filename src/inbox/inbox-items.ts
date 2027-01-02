import type {
  HarnessId,
  HeldTrigger,
  Repo,
  TerminalInfo,
  WorktreeInfo,
} from "@/bindings";
import { botOfChat, channelOfChat } from "@/chat/chat-store";
import type { ChatItem, Transcript } from "@/chat/chat-transcript";
import type { InboxHostAsk } from "@/inbox/host-asks-store";

export type InboxPermission = Extract<ChatItem, { kind: "permission" }>;
export type InboxQuestion = Extract<ChatItem, { kind: "question" }>;

/** `permission` and `needsYou` wait on a decision, `done` on a look; `working` waits on nobody. */
export type InboxKind = "permission" | "needsYou" | "done" | "working";

export interface InboxItem {
  key: string;
  kind: InboxKind;
  worktree: string;
  /** Project and branch; the folder's name when the project is not loaded. */
  place: string;
  harness: HarnessId | null;
  /** The conversation's name, when the agent gave it one. */
  title: string | null;
  sessionId?: string;
  chatId?: string;
  /** The conversation it shows in, when `chatId` is one of its workers'. */
  origin?: string;
  /** A card of a `bot_*` tool waits in this conversation. */
  decisions?: boolean;
  /** The request of a host's bot behind `decisions`. */
  hostAsk?: InboxHostAsk;
  /** An automated run that waits for the person to start it. */
  held?: HeldTrigger;
  /** Two bots reached the limit of their private conversation. */
  limit?: boolean;
  permission?: InboxPermission;
  question?: InboxQuestion;
}

const ORDER: InboxKind[] = ["permission", "needsYou", "done", "working"];

/** Everything an agent is waiting with, or working on, in every workspace. Oldest first inside a kind. */
export function inboxItems(
  sessions: readonly TerminalInfo[],
  chats: readonly {
    id: string;
    worktree: string;
    agent: HarnessId;
    transcript?: Transcript;
    unseen?: boolean;
    title?: string;
    /** Names it instead of the worktree, for a bot's conversation. */
    place?: string;
    origin?: string;
  }[],
  repos: readonly Repo[],
  worktrees: Readonly<Record<string, readonly WorktreeInfo[] | undefined>>,
): InboxItem[] {
  const places = new Map<string, string>();
  for (const repo of repos)
    for (const entry of worktrees[repo.id] ?? [])
      places.set(entry.path, `${repo.name} / ${entry.branch ?? entry.name}`);
  const placeOf = (path: string) =>
    places.get(path) ?? path.split(/[/\\]/).pop() ?? path;

  const items: InboxItem[] = [];
  for (const chat of chats) {
    const { id, worktree, agent, transcript, unseen, title, origin } = chat;
    const place = chat.place ?? placeOf(worktree);
    if (unseen && !transcript?.busy)
      items.push({
        key: `chat:${id}:done`,
        kind: "done",
        worktree,
        place,
        harness: agent,
        title: title ?? null,
        chatId: id,
      });
    for (const item of transcript?.items ?? [])
      if (item.kind === "question")
        items.push({
          key: `chat:${id}:q${item.id}`,
          kind: "needsYou",
          worktree,
          place,
          harness: agent,
          title: item.questions[0]?.question ?? null,
          chatId: id,
          origin,
          question: item,
        });
      else if (item.kind === "permission")
        items.push({
          key: `chat:${id}:${item.id}`,
          kind: "permission",
          worktree,
          place,
          harness: agent,
          title: item.tool.title,
          chatId: id,
          origin,
          permission: item,
        });
  }
  for (const session of [...sessions].sort(
    (a, b) => a.startedAt - b.startedAt,
  )) {
    const status = session.agentStatus;
    if (
      !session.running ||
      (status !== "needsYou" && status !== "done" && status !== "working")
    )
      continue;
    items.push({
      key: `session:${session.id}`,
      kind: status,
      worktree: session.worktreePath,
      place: placeOf(session.worktreePath),
      harness: session.harness,
      title: session.title,
      sessionId: session.id,
    });
  }
  return items.sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
}

/** What the badge counts: things that wait on the user, not work in progress. */
export const waiting = (items: readonly InboxItem[]) =>
  items.filter((item) => item.kind !== "working");

/** The bot or channel an item belongs to, as `bot:<id>` or `channel:<id>`. */
export function botOfItem({ held, chatId, origin }: InboxItem) {
  if (held) return `bot:${held.bot}` as const;
  const chat = origin ?? chatId;
  if (!chat) return undefined;
  const bot = botOfChat(chat);
  if (bot) return `bot:${bot}` as const;
  const channel = channelOfChat(chat);
  return channel ? (`channel:${channel}` as const) : undefined;
}

/** What waits on the person in bots and channels. */
export const waitingOnBots = (items: readonly InboxItem[]) =>
  waiting(items).filter((item) => botOfItem(item) !== undefined);
