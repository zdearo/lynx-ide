import { useId } from "react";

import type { AccessRequest } from "@/bindings";
import { configurationRows, isPending } from "@/bots/access-request-model";
import { Button } from "@/components/ui/button";
import { copy } from "@/ui-copy";

/**
 * A bot asks for a permission or a change to its own configuration. The card is the same for every kind:
 * a heading, what is asked, and the reason. A configuration change lists its fields by name, so the person
 * reviews the exact values. The answer is kept in the conversation, so the card still shows it after a reload.
 */
export function AccessRequestCard({
  request,
  reason,
  busy,
  warning,
  onDecide,
}: {
  request: AccessRequest;
  reason: string;
  /** A decision for this request is on its way: its buttons wait. */
  busy: boolean;
  /** What approving risks, when it is more than the request says. */
  warning?: string;
  onDecide: (approve: boolean) => void;
}) {
  const text = copy.bots.access;
  const headingId = useId();
  const kind = request.kind ?? "project";
  const state = request.state ?? "pending";
  const change = request.configuration ?? null;
  // A change to another bot is titled by what it does to it.
  const operation =
    change?.operation === "forBot"
      ? change.change.operation
      : change?.operation;
  const review = kind === "githubReview" ? request.githubReview : null;
  const rows = review
    ? [
        {
          label: text.githubReview.pull,
          value: `${review.repository} #${review.review.number}`,
        },
        {
          label: text.githubReview.head,
          value: review.review.revision.headSha,
        },
        { label: text.githubReview.comment, value: review.review.draft.body },
        ...(review.review.draft.comments ?? []).map((comment) => ({
          label: `${comment.path}:${comment.line} · ${comment.side}`,
          value: comment.body,
        })),
      ]
    : change
      ? configurationRows(change)
      : null;
  const title =
    operation && operation !== "forBot"
      ? text.configuration[operation]
      : (text.kinds[kind] ?? text.kindFallback);
  const applied = change !== null && state === "approved";

  return (
    <section
      aria-labelledby={headingId}
      className="mt-1 grid gap-2 rounded-lg bg-muted/40 p-3"
    >
      <h3 id={headingId} className="font-medium">
        {title}
      </h3>
      {rows ? (
        <dl className="grid max-h-56 gap-2 overflow-auto rounded-md bg-muted p-2 text-meta">
          {rows.map((row) => (
            <div key={row.label} className="grid gap-0.5">
              <dt className="text-muted-foreground">{row.label}</dt>
              <dd
                className="whitespace-pre-wrap font-mono [overflow-wrap:anywhere]"
                dir="auto"
              >
                {row.value}
              </dd>
            </div>
          ))}
        </dl>
      ) : (
        <ul role="list" className="flex flex-wrap gap-1.5">
          {(request.items ?? []).map((item) => (
            <li
              key={item}
              className="rounded-md bg-muted px-2 py-0.5 font-mono text-meta break-all"
            >
              {item}
            </li>
          ))}
        </ul>
      )}
      {operation === "createBot" && (
        <p className="text-meta text-muted-foreground">
          {text.configuration.createHint}
        </p>
      )}
      <p className="whitespace-pre-wrap">{reason}</p>
      {warning && (
        <p className="rounded-md border border-destructive px-2 py-1 text-meta">
          {warning}
        </p>
      )}
      <p className="text-meta text-muted-foreground">
        {review && state === "approved"
          ? text.githubReview.requested
          : applied
            ? text.configuration.applied
            : text.states[state]}
      </p>
      {isPending(request) && (
        <div className="flex gap-2" aria-busy={busy}>
          <Button size="sm" disabled={busy} onClick={() => onDecide(true)}>
            {review ? text.githubReview.post : text.approve}
          </Button>
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={() => onDecide(false)}
          >
            {text.deny}
          </Button>
        </div>
      )}
    </section>
  );
}
