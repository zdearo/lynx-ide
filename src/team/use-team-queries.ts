import { useEffect, useState } from "react";

import { commands, events, type QueryView } from "@/bindings";
import { onTeamChanged } from "@/team/team-backend";

const NONE: QueryView[] = [];

/** The questions of a worktree's team, read again when the team changes or an agent's status does. */
export function useTeamQueries(worktree: string | null): QueryView[] {
  const [views, setViews] = useState<QueryView[]>([]);

  useEffect(() => {
    if (!worktree) return;
    let current = true;
    const read = () => {
      void commands.teamQueries(worktree).then((result) => {
        if (current && result.status === "ok") setViews(result.data);
      });
    };
    read();
    const stopTeam = onTeamChanged(read);
    const stopStatus = events.agentStatusChanged.listen(read);
    return () => {
      current = false;
      stopTeam();
      void stopStatus.then((unlisten) => unlisten());
    };
  }, [worktree]);

  // Without a worktree on the screen there are no questions to show, whatever was read before.
  return worktree ? views : NONE;
}
