import { useId, useState } from "react";

import type { TeamLastMessage } from "@/bindings";
import { CaretRightIcon } from "@/components/icons/line-icons";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { TurnChangesList } from "@/team/TurnChangesList";
import { carriesTurnChanges, openTurnChange } from "@/team/team-report";
import { useTurnChanges } from "@/team/use-turn-changes";
import { copy } from "@/ui-copy";

/**
 * The last report of the member picked on the map. Its files are behind a row, so the sheet stays short; a file opens in
 * Changes in the worktree its turn changed. A message that ended no turn has no files.
 */
export function TeamReportPanel({
  role,
  worktree,
  report,
}: {
  role: string;
  /** The worktree the turn changed: the worker's own, or the team's when it works there. */
  worktree: string;
  report: TeamLastMessage | null;
}) {
  const [filesOpen, setFilesOpen] = useState(false);
  const listId = useId();
  const changes = useTurnChanges(
    report && carriesTurnChanges(report.kind) ? report.id : null,
  );
  const count = changes?.files.length ?? 0;

  return (
    <section
      aria-label={copy.team.turnChanges.reportOf(role)}
      className="border-t border-hairline px-2.5 py-2.5"
    >
      <h3 className="px-1.5 text-nested font-semibold">
        {copy.team.latestReport}
      </h3>
      <p className="mt-1 px-1.5 text-nested break-words whitespace-pre-wrap">
        {report ? report.body : copy.team.noReport}
      </p>
      {changes && count > 0 && (
        <>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-expanded={filesOpen}
            aria-controls={filesOpen ? listId : undefined}
            className="mt-2 w-full justify-start px-1.5"
            onClick={() => setFilesOpen((open) => !open)}
          >
            {copy.team.turnChanges.fromTurn}
            <span className="ml-auto font-mono text-muted-foreground tabular-nums">
              {count}
            </span>
            <CaretRightIcon
              aria-hidden
              className={cn(
                "text-muted-foreground transition-transform",
                filesOpen && "rotate-90",
              )}
            />
          </Button>
          {filesOpen && (
            <div id={listId} className="mt-1 grid gap-1.5">
              <p
                className="truncate px-1.5 text-meta text-muted-foreground"
                title={worktree}
              >
                {copy.team.turnChanges.worktree(worktree)}
              </p>
              <TurnChangesList
                changes={changes}
                onOpen={(file) => openTurnChange(worktree, file)}
              />
            </div>
          )}
        </>
      )}
    </section>
  );
}
