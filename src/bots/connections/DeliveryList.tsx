import type { ConnectionView } from "@/bindings";
import { GitHubLink } from "@/bots/connections/GitHubLink";
import { copy } from "@/ui-copy";
import { botTriggers } from "@/ui-copy/bot-triggers";

const text = copy.bots.connections;
const githubEvents = botTriggers.githubEvents;
const hint = "text-meta leading-relaxed text-muted-foreground";

export function DeliveryList({
  view,
  notifyOnly,
}: {
  view: ConnectionView;
  notifyOnly?: boolean;
}) {
  const deliveries = notifyOnly
    ? view.recent.filter((delivery) => delivery.kind === "received").slice(0, 4)
    : view.recent;
  return (
    <ul
      className="divide-y divide-sidebar-border"
      aria-label={view.repo || text.webhookDeliveries}
    >
      {deliveries.map((delivery) => (
        <li key={delivery.id} className="grid min-w-0 gap-0.5 py-1.5">
          <span className="break-words text-nested">
            {delivery.kind === "test"
              ? text.testReceived
              : view.kind === "github"
                ? text.workflowFailed
                : view.kind === "githubEvents"
                  ? githubEvents.delivery
                  : text.webhookReceived}
            {notifyOnly && view.repo ? ` · ${view.repo}` : ""}
          </span>
          <span className={hint}>
            {delivery.kind !== "test" && delivery.runId
              ? `${text.run(delivery.runId)} · `
              : ""}
            {new Date(delivery.at * 1000).toLocaleString()}
          </span>
          {delivery.kind === "received" &&
            view.kind === "github" &&
            delivery.runId && (
              <GitHubLink repo={view.repo} page={delivery.runId} />
            )}
        </li>
      ))}
    </ul>
  );
}
