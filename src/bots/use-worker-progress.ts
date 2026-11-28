import { useEffect, useState } from "react";

import { commands, events } from "@/bindings";
import { onTeamChanged } from "@/team/team-backend";
import {
  mergeProgress,
  type WorkerProgressRow,
} from "@/bots/bot-worker-progress";

const NONE: WorkerProgressRow[] = [];

/**
 * The workers a bot's thread started, read again when the team changes or an agent's status does. `origins` are the
 * thread's sessions (`bot:<bot>:<thread>`, or `bot:<bot>:ch-<channel>` in a channel), one per bot that speaks there.
 */
export function useWorkerProgress(
  origins: readonly string[],
): WorkerProgressRow[] {
  const [rows, setRows] = useState<WorkerProgressRow[]>([]);
  const key = origins.join("\n");

  useEffect(() => {
    const list = key === "" ? [] : key.split("\n");
    let current = true;
    const read = () => {
      void Promise.all(
        list.map((origin) => commands.teamWorkerProgress(origin)),
      )
        .then((results) => {
          if (!current) return;
          setRows(
            mergeProgress(
              results.map((result) =>
                result.status === "ok" ? result.data : [],
              ),
            ),
          );
        })
        .catch(() => undefined);
    };
    if (list.length === 0) return;
    read();
    const stopTeam = onTeamChanged(read);
    const stopStatus = events.agentStatusChanged.listen(read);
    return () => {
      current = false;
      stopTeam();
      void stopStatus.then((unlisten) => unlisten());
    };
  }, [key]);

  // Without a thread there is nothing to show, whatever was read before.
  return key === "" ? NONE : rows;
}
