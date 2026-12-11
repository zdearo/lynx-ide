import { DeliveryList } from "@/bots/connections/DeliveryList";
import { useBotConnections } from "@/bots/connections/bot-connections-store";
import { copy } from "@/ui-copy";

const text = copy.bots.connections;

/** Read-only output of the connector's approved action, also reachable without opening setup. */
export function BotConnectionActivity({ botId }: { botId: string }) {
  const { connections } = useBotConnections(botId);
  const receipts = (connections ?? []).filter((view) =>
    view.recent.some((item) => item.kind === "received"),
  );
  if (!receipts.length) return null;
  return (
    <section
      className="border-b border-sidebar-border p-3"
      aria-label={text.activity}
      data-bot-connection-activity
    >
      <h3 className="text-nested font-semibold">{text.activity}</h3>
      {receipts.map((view) => (
        <DeliveryList view={view} key={view.id} notifyOnly />
      ))}
    </section>
  );
}
