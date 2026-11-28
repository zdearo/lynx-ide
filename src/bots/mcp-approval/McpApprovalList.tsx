import type { ConversationRef } from "@/bindings";
import { McpApprovalCard } from "@/bots/mcp-approval/McpApprovalCard";
import type { McpApprovalView } from "@/bots/mcp-approval/mcp-approval-model";
import { useMcpApprovals } from "@/bots/mcp-approval/use-mcp-approvals";
import { copy } from "@/ui-copy";

/** The requests a bot waits on in one conversation, each with its card. Renders nothing when none waits. */
export function McpApprovalList({
  botId,
  conversation,
}: {
  botId: string;
  conversation: ConversationRef;
}) {
  const { waiting, busy, error, answer } = useMcpApprovals(botId, conversation);
  return (
    <McpApprovalCards
      waiting={waiting}
      busy={busy}
      error={error}
      onAnswer={answer}
    />
  );
}

/** The cards of the requests waiting, and what the last answer failed with. */
export function McpApprovalCards({
  waiting,
  busy,
  error,
  onAnswer,
}: {
  waiting: readonly McpApprovalView[];
  /** The requests whose answer is being sent. */
  busy: ReadonlySet<string>;
  error: string | null;
  onAnswer: (id: string, approve: boolean) => void;
}) {
  const text = copy.bots.mcpApproval;
  if (waiting.length === 0 && error === null) return null;
  return (
    <div className="grid gap-2">
      {error !== null && (
        <p role="alert" className="text-meta text-destructive">
          {`${text.failed}: ${error}`}
        </p>
      )}
      {waiting.map((approval) => (
        <McpApprovalCard
          key={approval.id}
          approval={approval}
          busy={busy.has(approval.id)}
          onAnswer={onAnswer}
        />
      ))}
    </div>
  );
}
