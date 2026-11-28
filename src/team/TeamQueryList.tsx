import type { QueryView } from "@/bindings";
import { copy } from "@/ui-copy";

/**
 * The questions between members, each with the state it shows. It names the two members and the state; it never shows
 * the terminal's text, and a question that is still open says so.
 */
export function TeamQueryList({
  views,
  roleOf,
}: {
  views: readonly QueryView[];
  roleOf: (memberId: string) => string;
}) {
  if (views.length === 0) return null;
  return (
    <section
      aria-label={copy.team.queries.title}
      className="max-h-40 shrink-0 overflow-y-auto border-t px-3 py-2"
    >
      <h2 className="text-meta font-medium text-muted-foreground">
        {copy.team.queries.title}
      </h2>
      <ul className="mt-1.5 grid grid-cols-1 gap-1">
        {views.map(({ query, display }) => (
          <li
            key={query.id}
            className="flex min-w-0 items-center gap-2 text-nested"
          >
            <span className="min-w-0 flex-1 truncate">
              {copy.team.queries.from(
                roleOf(query.askerId),
                roleOf(query.targetId),
              )}
            </span>
            <span className="text-meta shrink-0 text-muted-foreground">
              {copy.team.queries.display[display]}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}
