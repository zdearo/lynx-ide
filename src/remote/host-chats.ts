import { useMemo } from "react";

import { useChatStore } from "@/chat/chat-store";
import { chatActivity, isAsking } from "@/chat/chat-transcript";
import { revealInProject } from "@/inbox/reveal-worktree";
import { useRemoteStore } from "@/remote/remote-ipc";

/** A conversation at work on a host, or waiting for the person. */
export interface HostChat {
  id: string;
  /** The conversation that shows it: its own, or its coordinator's. */
  chatId: string;
  kind: "chat" | "worker";
  title: string;
  worktree: string;
  waiting: boolean;
}

/**
 * The one place the machine screen lists, opens and stops a host's conversations. Whatever runs
 * them on the host, only this has to follow.
 */
export function useHostChats(hostId: string | undefined): HostChat[] {
  const chats = useChatStore((s) => s.chats);
  const workers = useChatStore((s) => s.workers);
  const transcripts = useChatStore((s) => s.transcripts);
  const checkouts = useRemoteStore((s) => s.checkouts);
  return useMemo(
    () => hostChats(hostId, { chats, workers, transcripts, checkouts }),
    [hostId, chats, workers, transcripts, checkouts],
  );
}

export function hostChats(
  hostId: string | undefined,
  {
    chats,
    workers,
    transcripts,
    checkouts,
  }: Pick<
    ReturnType<typeof useChatStore.getState>,
    "chats" | "workers" | "transcripts"
  > & { checkouts: readonly { id: string; hostId: string }[] },
): HostChat[] {
  const there = new Set(
    checkouts
      .filter((item) => item.hostId === hostId)
      .map((item) => `lynx-ssh://${item.id}`),
  );
  return chats
    .filter((chat) => there.has(chat.worktree))
    .flatMap((chat) => {
      const own: HostChat[] = [];
      const place = { chatId: chat.id, worktree: chat.worktree };
      if (chatActivity(chat.id, transcripts, {}))
        own.push({
          ...place,
          id: chat.id,
          kind: "chat",
          title: chat.title,
          waiting: !!transcripts[chat.id]?.items.some(isAsking),
        });
      for (const [id, worker] of Object.entries(workers)) {
        const at = transcripts[id];
        if (worker?.parent !== chat.id || !at) continue;
        const waiting = at.items.some(isAsking);
        if (at.busy || waiting)
          own.push({
            ...place,
            id,
            kind: "worker",
            title: worker.role,
            waiting,
          });
      }
      return own;
    });
}

export function openHostChat(chat: HostChat) {
  revealInProject(chat.worktree, { chatId: chat.chatId });
}

export function stopHostChat(chat: HostChat) {
  const store = useChatStore.getState();
  if (chat.kind === "worker") store.stopWorker(chat.id);
  else store.stop(chat.id);
}
