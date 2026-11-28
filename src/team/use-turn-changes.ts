import { useEffect, useState } from "react";

import { commands, type TurnChanges as TurnChangesRecord } from "@/bindings";
import { onTeamChanged } from "@/team/team-backend";
import type { TurnChanges } from "@/team/turn-changes";

/**
 * The contract exports the times as `number | null`; the screen shows them as numbers. A missing time is 0, and no
 * screen reads it.
 */
function turnChangesOf(record: TurnChangesRecord): TurnChanges {
  return {
    ...record,
    startedAt: record.startedAt ?? 0,
    endedAt: record.endedAt ?? 0,
  };
}

/** The changes of the turn behind a message, read again when the team changes. Null when none was kept. */
export function useTurnChanges(messageId: string | null): TurnChanges | null {
  const [changes, setChanges] = useState<TurnChanges | null>(null);

  useEffect(() => {
    if (!messageId) return;
    let current = true;
    const read = () => {
      void commands.teamTurnChanges(messageId).then((result) => {
        if (current) {
          setChanges(
            result.status === "ok" && result.data
              ? turnChangesOf(result.data)
              : null,
          );
        }
      });
    };
    read();
    const stop = onTeamChanged(read);
    return () => {
      current = false;
      stop();
    };
  }, [messageId]);

  return messageId ? changes : null;
}
