import { useEffect, useState } from "react";

import { commands, type IpcErrorKind } from "@/bindings";
import { Button } from "@/components/ui/button";
import { changeOf, useChangesStore } from "@/changes/changes-store";
import { useDiffModeStore } from "@/editor/diff-mode";
import type { LanguageName } from "@/editor/file-language";
import { DiffEditor } from "@/editor/DiffEditor";
import { documentKey, getDocument } from "@/editor/editor-documents";
import { editorFilePath, type OpenFile } from "@/editor/editor-store";
import { errorMessage } from "@/lib/error-message";
import { IpcRequestError, unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

type DiffState =
  | { status: "loading" }
  | { status: "ready"; original: string; modified: string }
  | { status: "error"; kind: IpcErrorKind | null; message: string };

function failureText(state: Extract<DiffState, { status: "error" }>): string {
  switch (state.kind) {
    case "binaryFile":
      return copy.diff.binary;
    case "fileTooLarge":
      return copy.diff.tooLarge;
    default:
      return state.message;
  }
}

/** Compares the selected Git states; only the manual HEAD view can include unsaved edits. */
export function FileDiffView({
  worktreePath,
  file,
  languageName,
}: {
  worktreePath: string;
  file: OpenFile;
  languageName: LanguageName | null;
}) {
  const realPath = editorFilePath(file);
  const mode = useDiffModeStore((state) => state.mode);
  // A new version of the changes means the files may have changed: look again.
  const version = useChangesStore(
    (state) => state.byWorktree[worktreePath]?.version,
  );
  const change = useChangesStore((state) =>
    changeOf(state.byWorktree[worktreePath], realPath),
  );
  // A tab of an old commit compares that commit with its parent; the others follow the picked source.
  const isHead = !file.commit && file.diffSource.kind === "head";
  const isUnstaged = !file.commit && file.diffSource.kind === "unstaged";
  // After a staged rename the index already has the new name. Only a rename
  // (or copy) still in the working tree needs the old path on the index side.
  const originalPath =
    isUnstaged &&
    change?.unstaged !== "renamed" &&
    change?.unstaged !== "copied"
      ? null
      : file.originalPath;
  const [state, setState] = useState<DiffState>({ status: "loading" });
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let current = true;
    void (async () => {
      try {
        const read = await unwrap(
          commands.readFileDiff(
            worktreePath,
            realPath,
            originalPath,
            file.commit
              ? { kind: "commit", hash: file.commit.hash }
              : file.diffSource,
          ),
        );
        if (!current) return;
        const next = {
          status: "ready" as const,
          original: read.original ?? "",
          modified: read.modified ?? "",
        };
        // Same texts: keep the object, so the view is not rebuilt and loses its place.
        setState((previous) =>
          previous.status === "ready" &&
          previous.original === next.original &&
          previous.modified === next.modified
            ? previous
            : next,
        );
      } catch (error) {
        if (!current) return;
        setState({
          status: "error",
          kind: error instanceof IpcRequestError ? error.kind : null,
          message: errorMessage(error),
        });
      }
    })();
    return () => {
      current = false;
    };
  }, [
    worktreePath,
    realPath,
    originalPath,
    file.commit,
    file.diffSource,
    file.revision,
    version,
    attempt,
  ]);

  if (state.status === "loading") {
    return (
      <p className="px-4 pt-3 text-ui text-muted-foreground" aria-busy="true">
        {copy.diff.loading}
      </p>
    );
  }

  if (state.status === "error") {
    return (
      <div className="px-4 pt-3" role="alert">
        <p className="text-ui text-destructive">{copy.diff.failed}</p>
        <p className="mt-1 text-meta break-words text-muted-foreground">
          {failureText(state)}
        </p>
        {state.kind === null && (
          <Button
            variant="outline"
            size="sm"
            className="mt-2"
            onClick={() => setAttempt((count) => count + 1)}
          >
            {copy.diff.retry}
          </Button>
        )}
      </div>
    );
  }

  // The manual HEAD preview can show unsaved edits. Staged and Unstaged report on-disk Git state.
  const kept =
    !file.reviewPath && file.dirty && isHead
      ? getDocument(documentKey(worktreePath, file.path))
      : undefined;
  const modifiedText =
    kept?.revision === file.revision
      ? kept.state.doc.toString()
      : state.modified;

  if (state.original === modifiedText && (!isHead || !change)) {
    return (
      <p className="px-4 pt-3 text-ui text-muted-foreground">
        {copy.diff.noChanges}
      </p>
    );
  }

  return (
    <DiffEditor
      path={realPath}
      languageName={languageName}
      original={state.original}
      modified={modifiedText}
      mode={mode}
    />
  );
}
