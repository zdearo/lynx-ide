import type { HarnessId, Repo, TerminalInfo, WorktreeInfo } from "@/bindings";
import type { ChatItem, Transcript } from "@/chat/chat-transcript";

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
  for (const { id, worktree, agent, transcript, unseen, title } of chats) {
    if (unseen && !transcript?.busy)
      items.push({
        key: `chat:${id}:done`,
        kind: "done",
        worktree,
        place: placeOf(worktree),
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
          place: placeOf(worktree),
          harness: agent,
          title: item.questions[0]?.question ?? null,
          chatId: id,
          question: item,
        });
      else if (item.kind === "permission")
        items.push({
          key: `chat:${id}:${item.id}`,
          kind: "permission",
          worktree,
          place: placeOf(worktree),
          harness: agent,
          title: item.tool.title,
          chatId: id,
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
