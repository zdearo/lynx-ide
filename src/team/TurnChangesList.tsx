import { Button } from "@/components/ui/button";
import {
  countTurnKinds,
  opensInChanges,
  type TurnChanges,
  type TurnFile,
} from "@/team/turn-changes";
import { copy } from "@/ui-copy";

/**
 * The files a turn changed, under the report that ended it. A path that still differs opens in Changes; the others
 * are only named. A shared worktree says the changes were seen, not whose they are.
 */
export function TurnChangesList({
  changes,
  onOpen,
}: {
  changes: TurnChanges | null;
  onOpen: (file: TurnFile) => void;
}) {
  if (!changes) return null;
  const counts = countTurnKinds(changes.files);

  return (
    <section
      aria-label={copy.team.turnChanges.title}
      className="flex flex-col gap-1.5 border-t pt-2"
    >
      <h4 className="text-meta font-medium text-muted-foreground">
        {copy.team.turnChanges.title}
      </h4>
      {changes.shared && (
        <p className="text-meta text-muted-foreground">
          {copy.team.turnChanges.shared}
        </p>
      )}
      {changes.files.length === 0 ? (
        <p className="text-nested text-muted-foreground">
          {copy.team.turnChanges.none}
        </p>
      ) : (
        <ul className="grid grid-cols-1 gap-1">
          {changes.files.map((file) => (
            <li
              key={`${file.kind}:${file.path}`}
              className="flex min-w-0 items-center gap-2 text-nested"
            >
              <span className="text-meta shrink-0 text-muted-foreground">
                {copy.team.turnChanges.kind[file.kind]}
              </span>
              {opensInChanges(file.kind) ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  aria-label={copy.team.turnChanges.open(file.path)}
                  title={copy.team.turnChanges.open(file.path)}
                  className="h-6 min-w-0 flex-1 justify-start truncate px-1"
                  onClick={() => onOpen(file)}
                >
                  {file.path}
                </Button>
              ) : (
                <span className="min-w-0 flex-1 truncate">{file.path}</span>
              )}
            </li>
          ))}
        </ul>
      )}
      {changes.truncated && (
        <p className="text-meta text-muted-foreground">
          {copy.team.turnChanges.truncated}
        </p>
      )}
      <span className="sr-only">
        {Object.entries(counts)
          .filter(([, count]) => count > 0)
          .map(([kind, count]) => `${count} ${kind}`)
          .join(", ")}
      </span>
    </section>
  );
}
