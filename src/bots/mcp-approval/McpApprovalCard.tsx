import { useId } from "react";

import { Button } from "@/components/ui/button";
import type { McpApprovalView } from "@/bots/mcp-approval/mcp-approval-model";
import { copy } from "@/ui-copy";

/**
 * A call a bot waits on, shown in the conversation it came from. It shows the exact arguments the approval
 * runs with, and answers only this request. The parent sends one answer at a time and removes the request
 * once the app accepts the answer.
 */
export function McpApprovalCard({
  approval,
  busy,
  onAnswer,
}: {
  approval: McpApprovalView;
  busy: boolean;
  onAnswer: (id: string, approve: boolean) => void;
}) {
  const text = copy.bots.mcpApproval;
  const headingId = useId();
  return (
    <section
      aria-labelledby={headingId}
      className="mt-1 grid gap-2 rounded-lg border border-border bg-muted/40 p-3"
    >
      <h3 id={headingId} className="font-medium">
        {text.title}
      </h3>
      <dl className="grid gap-1 text-ui">
        <Field
          label={text.connection}
          value={`${approval.server} · ${text.fingerprint(approval.fingerprint)}`}
        />
        <Field label={text.target} value={approval.target} />
        <Field label={text.tool} value={approval.tool} />
      </dl>
      <p className="text-meta text-muted-foreground">{text.argumentsHint}</p>
      <pre
        aria-label={text.arguments}
        tabIndex={0}
        className="max-h-48 overflow-auto rounded-md bg-muted p-2 font-mono text-meta break-all whitespace-pre-wrap"
      >
        {approval.argumentsText}
      </pre>
      <p className="text-meta text-muted-foreground">{text.waiting}</p>
      <p className="text-meta text-muted-foreground">{text.resumeHint}</p>
      <div className="flex gap-2">
        <Button
          size="sm"
          disabled={busy}
          onClick={() => onAnswer(approval.id, true)}
        >
          {text.approve}
        </Button>
        <Button
          size="sm"
          variant="outline"
          disabled={busy}
          onClick={() => onAnswer(approval.id, false)}
        >
          {text.reject}
        </Button>
      </div>
    </section>
  );
}

function Field({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex flex-wrap gap-x-2">
      <dt className="text-meta text-muted-foreground">{label}</dt>
      <dd className="font-mono break-all">{value}</dd>
    </div>
  );
}
