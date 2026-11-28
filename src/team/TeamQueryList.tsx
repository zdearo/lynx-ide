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
      className="border-t border-hairline px-2.5 py-2.5"
    >
      <h3 className="px-1.5 text-nested font-semibold">
        {copy.team.queries.title}
      </h3>
      <ul className="mt-1 grid grid-cols-1 gap-1">
        {views.map(({ query, display }) => (
          <li
            key={query.id}
            className="flex min-w-0 items-center gap-2 px-1.5 text-nested"
          >
            <span className="min-w-0 flex-1 truncate">
              {copy.team.queries.from(
                roleOf(query.askerId),
                roleOf(query.targetId),
              )}
            </span>
            <span className="shrink-0 text-meta text-muted-foreground">
              {copy.team.queries.display[display]}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}
