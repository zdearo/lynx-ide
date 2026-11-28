import type { TurnRecord } from "@/bindings";
import { Button } from "@/components/ui/button";
import { copy } from "@/ui-copy";

/** Under a message whose answer was cut short: said plainly, with the one way to ask again. */
export function InterruptedNotice({ onRetry }: { onRetry: () => void }) {
  const text = copy.bots.chat;
  return (
    <div className="mt-1 flex flex-wrap items-center gap-2 text-meta text-muted-foreground">
      <span>{text.interrupted}</span>
      <Button size="sm" variant="outline" onClick={onRetry}>
        {text.tryAgain}
      </Button>
    </div>
  );
}

/**
 * The messages waiting for their turn, after the reply being written. Each one can be cancelled until its
 * turn starts; when nothing is written, the queue can be sent now, as after the app was reopened.
 */
export function QueuedTurns({
  turns,
  canSend,
  onCancel,
  onSend,
}: {
  turns: TurnRecord[];
  canSend: boolean;
  onCancel: (turn: string) => void;
  onSend: () => void;
}) {
  const text = copy.bots.chat;
  return (
    <section aria-label={text.queued} className="grid gap-2 pl-9">
      <ul role="list" className="grid gap-2">
        {turns.map((turn) => (
          <li
            key={turn.question.id}
            className="flex items-start gap-3 rounded-md border border-dashed border-border px-3 py-2 text-ui"
          >
            <span className="min-w-0 flex-1 break-words whitespace-pre-wrap">
              {turn.question.text}
            </span>
            <span className="text-meta text-muted-foreground">
              {text.queued}
            </span>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => onCancel(turn.question.id)}
            >
              {text.cancelQueued}
            </Button>
          </li>
        ))}
      </ul>
      {canSend && (
        <Button
          size="sm"
          variant="outline"
          className="justify-self-start"
          onClick={onSend}
        >
          {text.sendQueued}
        </Button>
      )}
    </section>
  );
}
