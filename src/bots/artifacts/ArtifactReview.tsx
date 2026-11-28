import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import {
  type ArtifactActions,
  type ArtifactErrorKind,
  type ArtifactState,
  canAskDraft,
  commentsOn,
  draftDiff,
  errorKindOf,
} from "@/bots/artifacts/artifact-model";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

type ArtifactReviewProps = {
  state: ArtifactState;
  actions: ArtifactActions;
  /** The bot has confidential sources: nothing here can be sent to it or saved from it. */
  confidential: boolean;
};

const SIGN = { added: "+", removed: "−", same: " " } as const;

/// One artifact: its versions, the comments on the one being read, and the draft waiting for an answer. It
/// shows what it is given and asks the parent for each change; a failed change keeps everything as it was,
/// and says why.
export function ArtifactReview({
  state,
  actions,
  confidential,
}: ArtifactReviewProps) {
  const [picked, setPicked] = useState<number | null>(null);
  const [comment, setComment] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<ArtifactErrorKind | null>(null);

  const shown = state.versions.find(
    (version) => version.version === (picked ?? state.head),
  );
  const notes = shown ? commentsOn(state, shown.version) : [];
  const draft = state.draft;
  const diff = draftDiff(state);
  const canAsk = canAskDraft(state, { busy: pending, confidential });

  const run = async (action: () => Promise<void>) => {
    setPending(true);
    setError(null);
    try {
      await action();
    } catch (failure) {
      setError(errorKindOf(failure));
    } finally {
      setPending(false);
    }
  };

  return (
    <section
      aria-label={`${copy.bots.artifacts.title}: ${state.name}`}
      className="grid grid-cols-1 gap-4"
    >
      <div
        role="group"
        aria-label={copy.bots.artifacts.versions}
        className="flex flex-wrap gap-1"
      >
        {state.versions.map((version) => (
          <Button
            key={version.version}
            size="sm"
            variant={version.version === shown?.version ? "secondary" : "ghost"}
            aria-pressed={version.version === shown?.version}
            onClick={() => setPicked(version.version)}
          >
            {copy.bots.artifacts.version(version.version)}
          </Button>
        ))}
      </div>

      {shown ? (
        <pre className="max-h-72 overflow-auto whitespace-pre-wrap rounded-md border border-border p-3 text-ui">
          {shown.text}
        </pre>
      ) : (
        <p className="text-ui text-muted-foreground">
          {copy.bots.artifacts.noVersion}
        </p>
      )}

      {shown ? (
        <div className="grid grid-cols-1 gap-2">
          <h3 className="text-meta font-medium">
            {copy.bots.artifacts.comments}
          </h3>
          {notes.length === 0 ? (
            <p className="text-meta text-muted-foreground">
              {copy.bots.artifacts.noComments}
            </p>
          ) : (
            <ul className="grid grid-cols-1 gap-1 text-ui">
              {notes.map((note) => (
                <li key={note.id}>{note.text}</li>
              ))}
            </ul>
          )}
          <form
            className="grid grid-cols-1 gap-2"
            onSubmit={(event) => {
              event.preventDefault();
              const text = comment.trim();
              if (!text || !shown) return;
              void run(async () => {
                await actions.addComment(shown.version, text);
                setComment("");
              });
            }}
          >
            <label className="sr-only" htmlFor="artifact-comment">
              {copy.bots.artifacts.commentLabel}
            </label>
            <Textarea
              id="artifact-comment"
              rows={2}
              value={comment}
              placeholder={copy.bots.artifacts.commentPlaceholder}
              onChange={(event) => setComment(event.target.value)}
            />
            <Button
              type="submit"
              size="sm"
              variant="outline"
              disabled={pending || !comment.trim()}
            >
              {copy.bots.artifacts.addComment}
            </Button>
          </form>
        </div>
      ) : null}

      {draft && diff ? (
        <div className="grid grid-cols-1 gap-2 border-t border-border pt-3">
          <h3 className="text-ui font-medium">
            {copy.bots.artifacts.draftTitle}
          </h3>
          <p className="text-meta text-muted-foreground">
            {copy.bots.artifacts.basedOn(draft.basedOn ?? 0)}
          </p>
          {diff.every((line) => line.kind === "same") ? (
            <p className="text-meta text-muted-foreground">
              {copy.bots.artifacts.noChanges}
            </p>
          ) : (
            <ul
              aria-label={copy.bots.artifacts.draftTitle}
              className="max-h-72 overflow-auto rounded-md border border-border p-2 font-mono text-meta"
            >
              {diff.map((line, index) => (
                <li
                  key={index}
                  className={cn(
                    "whitespace-pre-wrap",
                    line.kind === "added" && "text-diff-added",
                    line.kind === "removed" && "text-diff-removed",
                  )}
                >
                  <span aria-hidden="true">{SIGN[line.kind]} </span>
                  {line.kind !== "same" ? (
                    <span className="sr-only">
                      {line.kind === "added"
                        ? copy.bots.artifacts.added
                        : copy.bots.artifacts.removed}
                      :{" "}
                    </span>
                  ) : null}
                  {line.text}
                </li>
              ))}
            </ul>
          )}
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              disabled={pending}
              onClick={() => void run(() => actions.acceptDraft(draft.id))}
            >
              {copy.bots.artifacts.accept}
            </Button>
            <Button
              size="sm"
              variant="outline"
              disabled={pending}
              onClick={() => void run(() => actions.discardDraft(draft.id))}
            >
              {copy.bots.artifacts.discard}
            </Button>
          </div>
        </div>
      ) : confidential ? (
        <p className="text-meta text-muted-foreground">
          {copy.bots.artifacts.confidential}
        </p>
      ) : (
        <Button
          size="sm"
          variant="outline"
          disabled={!canAsk}
          onClick={() => void run(() => actions.askDraft())}
        >
          {pending
            ? copy.bots.artifacts.askingDraft
            : copy.bots.artifacts.askDraft}
        </Button>
      )}

      {error ? (
        <p role="alert" className="text-meta text-destructive">
          {copy.bots.artifacts.errors[error]}
        </p>
      ) : null}
    </section>
  );
}
