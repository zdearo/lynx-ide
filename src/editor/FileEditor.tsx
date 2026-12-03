import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { useChangesStore } from "@/changes/changes-store";
import { CodeEditor } from "@/editor/CodeEditor";
import { FileDiffView } from "@/editor/FileDiffView";
import { ImageView } from "@/editor/ImageView";
import { LanguageModeSelect } from "@/editor/LanguageModeSelect";
import {
  useEditorLanguageMode,
  useEditorLanguageModes,
} from "@/editor/editor-language-modes";
import { resolveLanguage, type LanguageName } from "@/editor/file-language";
import { FileToolbar } from "@/editor/FileToolbar";
import { documentKey, liveText } from "@/editor/editor-documents";
import {
  editorFilePath,
  openWorkingDiff,
  useEditorStore,
  type OpenFile,
} from "@/editor/editor-store";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";

// How long to wait before trying an autosave again while the previous write is running.
const SAVE_RETRY_MS = 300;

function openFailure(file: OpenFile): string {
  switch (file.errorKind) {
    case "fileTooLarge":
      return copy.editor.tooLarge;
    case "binaryFile":
      return copy.editor.binary;
    case "notAFile":
      return copy.editor.notAFile;
    default:
      return file.error ?? copy.editor.openFailed;
  }
}

/** The central area while a file is on screen: a toolbar over the editor or the diff. */
export function FileEditor({
  worktreePath,
  file,
}: {
  worktreePath: string;
  file: OpenFile;
}) {
  const path = editorFilePath(file);
  const languageMode = useEditorLanguageMode(worktreePath, path);
  const languageName = resolveLanguage(path, languageMode);
  const picker = !file.imageUrl && file.status !== "error" && (
    <LanguageModeSelect
      path={path}
      mode={languageMode}
      onChange={(mode) =>
        useEditorLanguageModes.getState().setMode(worktreePath, path, mode)
      }
    />
  );
  const change = useChangesStore((state) =>
    state.byWorktree[worktreePath]?.files.find(
      (entry) => entry.path === file.path,
    ),
  );
  return (
    <div className="flex h-full min-h-0 flex-col">
      {file.view === "diff" && (
        <FileToolbar
          worktreePath={worktreePath}
          file={file}
          languagePicker={picker}
        />
      )}
      {file.view === "edit" && (
        <div className="flex min-h-8 shrink-0 items-center gap-2 border-b border-border px-3 text-meta text-muted-foreground">
          <span className="min-w-0 flex-1 truncate font-mono" title={file.path}>
            {file.path}
          </span>
          {file.saving ? (
            <span>{copy.editor.saving}</span>
          ) : file.dirty ? (
            <span>{copy.editor.unsaved}</span>
          ) : null}
          {picker}
          {change && !file.imageUrl && (
            <Button
              variant="ghost"
              size="xs"
              onClick={() => {
                void openWorkingDiff(
                  worktreePath,
                  file.path,
                  change.originalPath,
                );
              }}
            >
              {copy.files.viewDiff}
            </Button>
          )}
        </div>
      )}
      <div className="min-h-0 flex-1">
        {file.view === "diff" ? (
          <FileDiffView
            key={`${file.path}:${file.diffSource.kind}`}
            worktreePath={worktreePath}
            file={file}
            languageName={languageName}
          />
        ) : (
          <EditView
            worktreePath={worktreePath}
            file={file}
            languageName={languageName}
          />
        )}
      </div>
    </div>
  );
}

function EditView({
  worktreePath,
  file,
  languageName,
}: {
  worktreePath: string;
  file: OpenFile;
  languageName: LanguageName | null;
}) {
  const store = useEditorStore.getState();
  const id = documentKey(worktreePath, file.path);

  // Typing saves by itself after a pause. A file that changed on disk waits for the user's
  // choice, and one the store no longer calls dirty (reloaded, saved) has nothing to write.
  function autosave(text: string) {
    const current = useEditorStore
      .getState()
      .files[worktreePath]?.find((candidate) => candidate.path === file.path);
    if (!current?.dirty || current.conflict) return;
    // Two writes at once would make the second one see the first as a change on disk.
    if (current.saving) {
      setTimeout(() => autosave(liveText(id) ?? text), SAVE_RETRY_MS);
      return;
    }
    void save(text);
  }

  async function save(text: string, force = false) {
    try {
      const outcome = await store.save(worktreePath, file.path, text, force);
      if (outcome === "saved") {
        // The backend's changes are read again so the diff on screen is new, even when the list is not.
        void useChangesStore.getState().refresh(worktreePath);
      }
    } catch (error) {
      toast.error(copy.editor.saveFailed, { description: errorMessage(error) });
    }
  }

  if (file.status === "loading") {
    return (
      <p className="px-4 pt-3 text-ui text-muted-foreground" aria-busy="true">
        {copy.editor.loading}
      </p>
    );
  }

  if (file.status === "error") {
    return (
      <div className="px-4 pt-3" role="alert">
        <p className="text-ui text-destructive">{openFailure(file)}</p>
        {file.errorKind === null && (
          <Button
            variant="outline"
            size="sm"
            className="mt-2"
            onClick={() => void store.reload(worktreePath, file.path)}
          >
            {copy.editor.retry}
          </Button>
        )}
      </div>
    );
  }

  if (file.imageUrl) return <ImageView name={file.name} url={file.imageUrl} />;

  return (
    <div className="flex h-full min-h-0 flex-col">
      {file.conflict && (
        <div
          role="alert"
          className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-border bg-sidebar px-3 py-1.5 text-ui"
        >
          <span className="font-medium">{copy.editor.conflictTitle}</span>
          <span className="text-muted-foreground">
            {copy.editor.conflictBody}
          </span>
          <span className="ml-auto flex gap-2">
            <Button
              variant="outline"
              size="xs"
              onClick={() => void store.reload(worktreePath, file.path)}
            >
              {copy.editor.reload}
            </Button>
            <Button
              size="xs"
              onClick={() => {
                const text = liveText(id);
                if (text !== undefined) void save(text, true);
              }}
            >
              {copy.editor.overwrite}
            </Button>
          </span>
        </div>
      )}
      <div className="min-h-0 flex-1">
        <CodeEditor
          key={`${id}:${file.revision}`}
          documentId={id}
          path={file.path}
          languageName={languageName}
          revision={file.revision}
          text={file.text}
          onChange={() => store.markDirty(worktreePath, file.path)}
          onSave={(text) => void save(text)}
          onAutosave={autosave}
        />
      </div>
    </div>
  );
}
