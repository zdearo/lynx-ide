import { useCallback, useEffect, useRef, useState } from "react";

import { commands, events, type ConversationRef } from "@/bindings";
import {
  canAnswer,
  type McpApprovalView,
  withoutAnswered,
} from "@/bots/mcp-approval/mcp-approval-model";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";

/**
 * The requests a conversation's bot waits on. They are read from the app, and read again whenever the app says
 * they changed. An answer is sent once: its request leaves the list when the app accepts it. A read that finishes
 * after a newer one is dropped, so an old reply never brings back a request that was already answered.
 */
export function useMcpApprovals(
  botId: string | null,
  conversation: ConversationRef,
) {
  const { kind, id } = conversation;
  const key = `${botId}:${kind}:${id}`;
  const [state, setState] = useState<{
    key: string;
    items: McpApprovalView[];
  }>({ key, items: [] });
  const [busy, setBusy] = useState<ReadonlySet<string>>(() => new Set());
  const [error, setError] = useState<{ key: string; message: string } | null>(
    null,
  );
  const reads = useRef(0);
  const invalidate = useCallback(() => ++reads.current, []);
  const flying = useRef(new Set<string>());

  const read = useCallback(() => {
    if (!botId) return;
    const turn = invalidate();
    unwrap(commands.botsMcpPending(botId, { kind, id }))
      .then((found) => {
        if (turn === reads.current) setState({ key, items: found });
      })
      .catch((failure: unknown) => {
        if (turn === reads.current)
          setError({ key, message: errorMessage(failure) });
      });
  }, [botId, kind, id, key, invalidate]);

  useEffect(() => {
    if (!botId) return;
    void read();
    let stop: (() => void) | undefined;
    let cancelled = false;
    void events.mcpApprovalsChanged
      .listen(({ payload }) => {
        const changed = payload.conversation;
        if (
          payload.bot === botId &&
          changed.kind === kind &&
          changed.id === id
        ) {
          void read();
        }
      })
      .then((unlisten) => {
        if (cancelled) unlisten();
        else stop = unlisten;
      });
    return () => {
      cancelled = true;
      invalidate();
      stop?.();
    };
  }, [botId, kind, id, read, invalidate]);

  const answer = useCallback(
    async (requestId: string, approve: boolean) => {
      if (!botId || !canAnswer(flying.current, requestId)) return;
      flying.current.add(requestId);
      setBusy(new Set(flying.current));
      setError(null);
      try {
        await unwrap(
          commands.botsMcpAnswer({
            bot: botId,
            conversation: { kind, id },
            id: requestId,
            decision: approve ? "approve" : "reject",
          }),
        );
        setState((current) =>
          current.key === key
            ? { key, items: withoutAnswered(current.items, requestId) }
            : current,
        );
      } catch (failure) {
        setError({ key, message: errorMessage(failure) });
        void read();
      } finally {
        flying.current.delete(requestId);
        setBusy(new Set(flying.current));
      }
    },
    [botId, kind, id, key, read],
  );

  return {
    waiting: state.key === key ? state.items : [],
    busy,
    // An error from another conversation is not about this one.
    error: error?.key === key ? error.message : null,
    answer,
  };
}
