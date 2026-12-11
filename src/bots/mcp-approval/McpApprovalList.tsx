import type { ConversationRef } from "@/bindings";
import { McpApprovalCard } from "@/bots/mcp-approval/McpApprovalCard";
import type { McpApprovalView } from "@/bots/mcp-approval/mcp-approval-model";
import { useMcpApprovals } from "@/bots/mcp-approval/use-mcp-approvals";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

/** The requests a bot waits on in one conversation, each with its card. Renders nothing when none waits. */
export function McpApprovalList({
  botId,
  conversation,
  className,
}: {
  botId: string;
  /** The conversation the gate holds the request in: the selected thread's real id, or the channel's. */
  conversation: ConversationRef;
  /** Laid out by the screen it sits in; only applied when a card is drawn. */
  className?: string;
}) {
  const { waiting, busy, error, answer } = useMcpApprovals(botId, conversation);
  return (
    <McpApprovalCards
      waiting={waiting}
      busy={busy}
      error={error}
      onAnswer={answer}
      className={className}
    />
  );
}

/** The cards of the requests waiting, and what the last answer failed with. */
export function McpApprovalCards({
  waiting,
  busy,
  error,
  onAnswer,
  className,
}: {
  waiting: readonly McpApprovalView[];
  /** The requests whose answer is being sent. */
  busy: ReadonlySet<string>;
  error: string | null;
  onAnswer: (id: string, approve: boolean) => void;
  className?: string;
}) {
  const text = copy.bots.mcpApproval;
  if (waiting.length === 0 && error === null) return null;
  return (
    <div className={cn("grid gap-2", className)}>
      {error !== null && (
        <p role="alert" className="text-meta text-destructive">
          {`${text.failed}: ${error}`}
        </p>
      )}
      {waiting.map((approval) => (
        <div
          key={approval.id}
          data-bot-tool-approval={approval.id}
          tabIndex={-1}
        >
          <McpApprovalCard
            approval={approval}
            busy={busy.has(approval.id)}
            onAnswer={onAnswer}
          />
        </div>
      ))}
    </div>
  );
}
