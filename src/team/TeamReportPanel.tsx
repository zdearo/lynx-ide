import { TurnChangesList } from "@/team/TurnChangesList";
import { carriesTurnChanges, openTurnChange } from "@/team/team-report";
import { useTurnChanges } from "@/team/use-turn-changes";
import { copy } from "@/ui-copy";

/**
 * The changes behind the last report of the member on the screen, with the worktree they were made in. A file opens in
 * Changes in that worktree; a message that ended no turn shows nothing.
 */
export function TeamReportPanel({
  role,
  worktree,
  messageId,
  kind,
}: {
  role: string;
  /** The worktree the turn changed: the worker's own, or the team's when it works there. */
  worktree: string;
  messageId: string;
  kind: string;
}) {
  const changes = useTurnChanges(carriesTurnChanges(kind) ? messageId : null);
  if (!changes) return null;

  return (
    <section
      aria-label={copy.team.turnChanges.reportOf(role)}
      className="flex max-h-56 shrink-0 flex-col gap-1 overflow-y-auto border-t px-3 py-2"
    >
      <h2 className="text-meta font-medium text-muted-foreground">
        {copy.team.turnChanges.reportOf(role)}
      </h2>
      <p className="text-meta truncate text-muted-foreground" title={worktree}>
        {copy.team.turnChanges.worktree(worktree)}
      </p>
      <TurnChangesList
        changes={changes}
        onOpen={(file) => openTurnChange(worktree, file)}
      />
    </section>
  );
}
