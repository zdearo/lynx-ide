import { useEffect, useState } from "react";

import { commands, events, type RunningCommand } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";

const NONE: RunningCommand[] = [];

/** The commands a bot left running; none without a bot. */
export function useRunningCommands(botId: string | null) {
  const [read, setRead] = useState<{ bot: string; rows: RunningCommand[] }>();
  useEffect(() => {
    if (!botId) return;
    let live = true;
    let revision = 0;
    const refresh = () => {
      const next = ++revision;
      void unwrap(commands.botsRunningCommands(botId)).then(
        (rows) => {
          if (live && revision === next) setRead({ bot: botId, rows });
        },
        () => {},
      );
    };
    refresh();
    const exits = events.terminalExit.listen(refresh);
    const activity = events.botCommandsChanged.listen(({ payload }) => {
      if (payload.bot === botId) refresh();
    });
    return () => {
      live = false;
      void exits.then((dispose) => dispose());
      void activity.then((dispose) => dispose());
    };
  }, [botId]);
  return read && read.bot === botId ? read.rows : NONE;
}
