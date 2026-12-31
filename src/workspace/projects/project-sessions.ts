import type { HarnessId, TerminalInfo, WorktreeInfo } from "@/bindings";
import type { Chat } from "@/chat/chat-store";
import {
  chatActivity,
  isAsking,
  type Transcript,
} from "@/chat/chat-transcript";
import { tabTitles } from "@/terminal/terminal-tab-title";

export interface ProjectSession {
  /** A worker is one a bot asked for. */
  kind: "chat" | "terminal" | "worker";
  id: string;
  worktree: string;
  /** The branch, for a session outside the project's original worktree. */
  branch: string | null;
  title: string;
  /** Null for a plain shell. */
  harness: HarnessId | null;
  status: "working" | "needsYou" | "done" | null;
  /** The bot or channel that asked for it. */
  by?: string;
  startedAt: number;
  /** Last activity; a terminal has only its start. */
  updatedAt: number;
  archived?: boolean;
  /** Working, waiting, done, or a terminal whose process runs. */
  active: boolean;
}

/** A project's conversations and terminals in the order they started, so rows do not jump. */
export function projectSessions(
  worktrees: readonly WorktreeInfo[],
  chats: readonly Chat[],
  transcripts: Readonly<Record<string, Transcript | undefined>>,
  agents: Readonly<Record<string, HarnessId | undefined>>,
  terminals: readonly TerminalInfo[],
  unseen: Readonly<Record<string, boolean | undefined>> = {},
  workers: Readonly<
    Record<
      string,
      | {
          parent: string;
          task?: string;
          agent?: HarnessId;
          worktree?: string;
          startedAt?: number;
        }
      | undefined
    >
  > = {},
  askedBy: (parent: string) => string | undefined = () => undefined,
  /** Only the history lists the archived ones. */
  withArchived = false,
): ProjectSession[] {
  return worktrees
    .flatMap((worktree) => {
      const branch = worktree.isMain
        ? null
        : (worktree.branch ?? worktree.name);
      const place = { worktree: worktree.path, branch };
      const own = terminals.filter((s) => s.worktreePath === worktree.path);
      const titles = tabTitles(own);
      const asked = Object.entries(workers).flatMap(
        ([id, worker]): ProjectSession[] => {
          if (!worker || worker.worktree !== worktree.path) return [];
          const by = askedBy(worker.parent);
          if (!by) return [];
          const transcript = transcripts[id];
          const busy = !!transcript?.busy;
          return [
            {
              ...place,
              kind: "worker",
              id,
              by,
              title: worker.task ?? "",
              harness: worker.agent ?? null,
              status: transcript?.items.some(isAsking)
                ? "needsYou"
                : busy
                  ? "working"
                  : null,
              active: busy,
              startedAt: worker.startedAt ?? 0,
              updatedAt: worker.startedAt ?? 0,
            },
          ];
        },
      );
      return [
        ...asked,
        ...chats
          .filter(
            (chat) =>
              chat.worktree === worktree.path &&
              (withArchived || !chat.archived),
          )
          .map((chat): ProjectSession => {
            const status =
              chatActivity(chat.id, transcripts, workers) ??
              (unseen[chat.id] ? "done" : null);
            return {
              ...place,
              kind: "chat",
              id: chat.id,
              title: chat.title,
              harness: agents[chat.id] ?? "opencode",
              status,
              active: status !== null,
              startedAt: chat.startedAt,
              updatedAt: chat.updatedAt ?? chat.startedAt,
              archived: chat.archived,
            };
          }),
        ...own.map((session): ProjectSession => {
          const status = session.agentStatus;
          return {
            ...place,
            kind: "terminal",
            id: session.id,
            title: session.title ?? titles.get(session.id) ?? session.shell,
            harness: session.harness,
            status:
              status === "working" || status === "needsYou" || status === "done"
                ? status
                : null,
            startedAt: session.startedAt,
            updatedAt: session.startedAt,
            active: session.running,
          };
        }),
      ];
    })
    .sort((a, b) => a.startedAt - b.startedAt);
}

/** A worker that is done: its conversation still shows it, the sidebar does not. */
export const finishedWorker = (row: ProjectSession) =>
  row.kind === "worker" && !row.active && !row.status;

/**
 * What a sidebar list holds: every terminal, and the conversations that run, wait for the person,
 * were opened since the app started or are on screen. Keeps the order given.
 */
export function listedSessions<Row extends ProjectSession>(
  rows: readonly Row[],
  onScreen: (row: Row) => boolean,
  opened: Readonly<Record<string, boolean | undefined>>,
) {
  return rows.filter(
    (row) =>
      onScreen(row) ||
      row.kind === "terminal" ||
      row.active ||
      row.status !== null ||
      (row.kind === "chat" && opened[row.id]),
  );
}

export type DateGroup = "today" | "yesterday" | "week" | "older";

/** By calendar day, and "week" for the six days before today. Times are Unix seconds. */
export function dateGroup(at: number, now: number): DateGroup {
  const midnight = (daysAgo: number) => {
    const day = new Date(now * 1000);
    day.setHours(0, 0, 0, 0);
    day.setDate(day.getDate() - daysAgo);
    return day.getTime() / 1000;
  };
  if (at >= midnight(0)) return "today";
  if (at >= midnight(1)) return "yesterday";
  return at >= midnight(6) ? "week" : "older";
}
