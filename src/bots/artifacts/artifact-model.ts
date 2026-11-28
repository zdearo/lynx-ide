import { lineDiff, type DiffLine } from "@/bots/artifacts/artifact-diff";

/// What a screen knows of one artifact. It mirrors `bot_artifact::Snapshot` plus the version texts; the
/// screen gets it from the IPC once that is wired, and the tests build it directly.
export type ArtifactVersion = { version: number; text: string };

export type ArtifactComment = {
  id: string;
  version: number;
  text: string;
  at: number;
};

export type ArtifactDraft = {
  id: string;
  basedOn: number | null;
  text: string;
  at: number;
  comments: string[];
};

export type ArtifactState = {
  name: string;
  /** The latest version, or null while the artifact has none. */
  head: number | null;
  /** Every version, oldest first. */
  versions: ArtifactVersion[];
  comments: ArtifactComment[];
  draft: ArtifactDraft | null;
};

/// The reasons an action can fail, as the screen names them. Each one has its own line of copy.
export type ArtifactErrorKind =
  | "conflict"
  | "draftChanged"
  | "draftExists"
  | "engine"
  | "emptyRevision"
  | "confidential"
  | "busy"
  | "other";

/// Thrown by the actions, so the screen knows which message to show.
export class ArtifactActionError extends Error {
  readonly kind: ArtifactErrorKind;

  constructor(kind: ArtifactErrorKind) {
    super(kind);
    this.kind = kind;
  }
}

export function errorKindOf(error: unknown): ArtifactErrorKind {
  return error instanceof ArtifactActionError ? error.kind : "other";
}

export function latestText(state: ArtifactState): string | null {
  const latest = state.versions.find((item) => item.version === state.head);
  return latest?.text ?? null;
}

/// A revision can be asked for when there is a version to revise, no draft is waiting, and the bot may write.
export function canAskDraft(
  state: ArtifactState,
  options: { busy: boolean; confidential: boolean },
): boolean {
  return (
    state.head !== null &&
    state.draft === null &&
    !options.busy &&
    !options.confidential
  );
}

export function commentsOn(
  state: ArtifactState,
  version: number,
): ArtifactComment[] {
  return state.comments.filter((comment) => comment.version === version);
}

/// The draft against the latest version: what the person is asked to accept.
export function draftDiff(state: ArtifactState): DiffLine[] | null {
  if (!state.draft) return null;
  return lineDiff(latestText(state) ?? "", state.draft.text);
}

/// What the screen asks of the backend. Each action throws an `ArtifactActionError` when it fails; the parent
/// wires these to the IPC commands once they exist.
export type ArtifactActions = {
  addComment(version: number, text: string): Promise<void>;
  askDraft(): Promise<void>;
  acceptDraft(draftId: string): Promise<void>;
  discardDraft(draftId: string): Promise<void>;
};
