import { useEffect, useState } from "react";
import { toast } from "sonner";

import { commands, type AccessRequest, type HostAsk } from "@/bindings";
import { refreshesBotsAfter } from "@/bots/access-request-model";
import { AccessRequestCard } from "@/bots/AccessRequestCard";
import { useBotPreviewStore } from "@/bots/bot-preview-store";
import { useBotsStore } from "@/bots/bots-store";
import { useChatStore } from "@/chat/chat-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/** The card of a host's request, shaped like the ones of this computer. */
function requestOf(ask: HostAsk): AccessRequest {
  if (ask.githubReview)
    return {
      kind: "githubReview",
      items: [],
      repoId: null,
      state: "pending",
      configuration: null,
      githubReview: ask.githubReview,
    };
  return {
    kind: ask.configuration ? "configuration" : "project",
    items: ask.configuration ? ask.items : [ask.projectName],
    repoId: ask.configuration ? null : ask.projectId,
    state: "pending",
    configuration: ask.configuration,
  };
}

/** What a bot of a host asked for in this conversation, over the composer. */
export function HostAsks({
  bot,
  chat,
  session,
}: {
  bot: string;
  chat: string;
  /** The label of the bot's session, when it is not the conversation's: a channel member's. */
  session?: string;
}) {
  const [asks, setAsks] = useState<HostAsk[]>([]);
  const [deciding, setDeciding] = useState<string | null>(null);
  // A request is made by a tool call, so the conversation moves when one appears.
  const moved = useChatStore((state) => {
    const transcript = state.transcripts[chat];
    return `${transcript?.busy} ${transcript?.items.length}`;
  });
  // A request about this computer arrives over the bridge, maybe after the turn ended.
  const revision = useBotPreviewStore((state) => state.revision);
  // The host names the conversation without its own id.
  const thread = session ?? chat.slice(chat.lastIndexOf(":") + 1);

  useEffect(() => {
    let current = true;
    unwrap(commands.botsHostAsks(bot))
      .then((found) => {
        if (current)
          setAsks(found.filter((ask) => ask.session.endsWith(`:${thread}`)));
      })
      // Out of reach: the machine strip already says so.
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [bot, thread, moved, revision]);

  async function decide(ask: HostAsk, approve: boolean) {
    setDeciding(ask.id);
    try {
      await unwrap(commands.botsHostDecide(bot, ask.id, approve));
      setAsks((found) => found.filter((one) => one.id !== ask.id));
      // The Inbox reads who still waits.
      useBotPreviewStore.getState().invalidate(bot);
      if (refreshesBotsAfter(requestOf(ask), approve))
        await useBotsStore.getState().load();
    } catch (error) {
      toast.error(copy.bots.access.failed, {
        description: errorMessage(error),
      });
    } finally {
      setDeciding(null);
    }
  }

  if (asks.length === 0) return null;
  return (
    <div className="mx-auto grid max-h-[50%] w-full max-w-4xl shrink-0 grid-cols-1 gap-2 overflow-y-auto px-4">
      {asks.map((ask) => (
        <AccessRequestCard
          key={ask.id}
          request={requestOf(ask)}
          reason={ask.reason}
          warning={ask.desktop ? copy.bots.access.desktopWarning : undefined}
          busy={deciding === ask.id}
          onDecide={(approve) => void decide(ask, approve)}
        />
      ))}
    </div>
  );
}
