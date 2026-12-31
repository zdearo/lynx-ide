import {
  CheckCircleIcon,
  CircleNotchIcon,
  ClockIcon,
  QuestionIcon,
  XCircleIcon,
} from "@phosphor-icons/react";

import type { BotStatus } from "@/bots/bot-status";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

const LOOK = {
  needsYou: { Icon: QuestionIcon, tone: "text-agent" },
  working: {
    Icon: CircleNotchIcon,
    tone: "text-agent [&>svg]:animate-spin motion-reduce:[&>svg]:animate-none",
  },
  waiting: { Icon: ClockIcon, tone: "text-muted-foreground" },
  failed: { Icon: XCircleIcon, tone: "text-destructive" },
  ready: { Icon: CheckCircleIcon, tone: "text-muted-foreground" },
} as const;

/** The state in an icon and in words. */
export function BotStatusMark({
  status,
  className,
  iconOnly = false,
  id,
}: {
  status: BotStatus;
  className?: string;
  /** For a narrow row: each state has its own shape, and the words stay for readers. */
  iconOnly?: boolean;
  id?: string;
}) {
  const { Icon, tone } = LOOK[status];
  return (
    <span
      id={id}
      title={iconOnly ? copy.bots.status[status] : undefined}
      data-bot-status={status}
      className={cn(
        "flex min-w-0 items-center gap-1 text-meta",
        tone,
        className,
      )}
    >
      <Icon aria-hidden className="size-3.5 shrink-0" />
      <span className={iconOnly ? "sr-only" : "truncate"}>
        {copy.bots.status[status]}
      </span>
    </span>
  );
}
