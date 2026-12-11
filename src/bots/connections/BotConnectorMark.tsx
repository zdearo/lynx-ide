import { WebhooksLogoIcon } from "@phosphor-icons/react";

import githubMark from "@/assets/connectors/github.svg";
import linearMark from "@/assets/connectors/linear.svg";
import sentryMark from "@/assets/connectors/sentry.svg";
import type { CatalogEntry } from "@/bots/connections/bot-catalog-model";
import { cn } from "@/lib/utils";

const marks = { github: githubMark, linear: linearMark, sentry: sentryMark };

export function BotConnectorMark({
  entry,
  className,
}: {
  entry: CatalogEntry;
  className?: string;
}) {
  if (entry === "webhook") {
    return <WebhooksLogoIcon aria-hidden="true" className={className} />;
  }
  return (
    <img
      alt=""
      className={cn("object-contain dark:invert", className)}
      draggable={false}
      src={marks[entry]}
    />
  );
}
