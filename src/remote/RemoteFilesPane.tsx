import { useEffect, useState } from "react";
import {
  FileCodeIcon,
  FolderIcon,
  ArrowUpIcon,
  ArrowsClockwiseIcon,
  FloppyDiskIcon,
  LinkSimpleIcon,
} from "@phosphor-icons/react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { CodeEditor } from "@/editor/CodeEditor";
import { DiffEditor } from "@/editor/DiffEditor";
import { liveText } from "@/editor/editor-documents";
import { languageNameFor } from "@/editor/file-language";
import { cn } from "@/lib/utils";
import { RemoteProblem, ConfirmRemoteAction } from "@/remote/RemoteForms";
import { useRemoteStore } from "@/remote/remote-ipc";
import {
  directoryKey,
  documentId,
  type RemoteDocument,
} from "@/remote/remote-store";
import { remoteCopy as copy } from "@/ui-copy/remote";

export function RemoteFilesPane({ checkoutId }: { checkoutId: string }) {
  const selection = useRemoteStore((s) => s.selection[checkoutId]);
  const directory = selection?.directory ?? "";
  const currentFile = selection?.file ?? null;
  const key = directoryKey(checkoutId, directory);
  const files = useRemoteStore((s) => s.files[key]);
  const listDirectory = (path: string) =>
    void useRemoteStore.getState().listDirectory(checkoutId, path);

  useEffect(() => {
    const state = useRemoteStore.getState();
    const path = state.selection[checkoutId]?.directory ?? "";
    void state.listDirectory(checkoutId, path);
  }, [checkoutId]);

  return (
    <div className="grid h-full min-h-0 grid-rows-[minmax(7rem,35%)_minmax(0,1fr)] sm:grid-cols-[minmax(10rem,15rem)_minmax(0,1fr)] sm:grid-rows-1">
      <section
        aria-label={copy.fileList}
        className="flex min-h-0 min-w-0 flex-col border-b border-hairline bg-sidebar sm:border-r sm:border-b-0"
      >
        <header className="flex min-h-9 shrink-0 items-center gap-1 border-b border-hairline px-2 py-1.5">
          {directory && (
            <TooltipIconButton
              label={copy.folderUp}
              onClick={() =>
                listDirectory(directory.split("/").slice(0, -1).join("/"))
              }
            >
              <ArrowUpIcon aria-hidden="true" />
            </TooltipIconButton>
          )}
          <span
            title={directory || copy.root}
            className="min-w-0 flex-1 truncate pl-1 text-meta text-muted-foreground"
          >
            {directory || copy.root}
          </span>
          <TooltipIconButton
            label={copy.refresh}
            onClick={() => listDirectory(directory)}
          >
            <ArrowsClockwiseIcon aria-hidden="true" />
          </TooltipIconButton>
        </header>
        {files?.phase === "loading" && (
          <p
            role="status"
            className="px-3 py-2 text-meta text-muted-foreground"
          >
            {copy.load}
          </p>
        )}
        {files?.phase === "error" && <RemoteProblem message={files.error} />}
        {files?.phase === "ready" && files.data.length === 0 && (
          <p className="px-3 py-2 text-meta text-muted-foreground">
            {copy.noFiles}
          </p>
        )}
        <ul className="min-h-0 flex-1 overflow-y-auto px-2 py-1.5">
          {files?.data?.map((entry) => (
            <li key={entry.path}>
              {entry.kind === "symlink" ? (
                <div
                  className="flex min-w-0 items-center gap-1.5 py-1 pl-2 text-ui text-muted-foreground"
                  title={copy.symlink}
                >
                  <LinkSimpleIcon aria-hidden="true" className="shrink-0" />
                  <span className="truncate">{entry.name}</span>
                  <span className="sr-only">{copy.symlink}</span>
                </div>
              ) : (
                <Button
                  variant="ghost"
                  size="sm"
                  title={entry.name}
                  aria-current={currentFile === entry.path || undefined}
                  className={cn(
                    "w-full justify-start px-2 text-ui font-normal",
                    currentFile === entry.path && "bg-card",
                  )}
                  onClick={() => {
                    if (entry.kind === "directory") listDirectory(entry.path);
                    else
                      void useRemoteStore
                        .getState()
                        .openFile(checkoutId, entry.path);
                  }}
                >
                  {entry.kind === "directory" ? (
                    <FolderIcon aria-hidden="true" />
                  ) : (
                    <FileCodeIcon aria-hidden="true" />
                  )}
                  <span className="min-w-0 truncate">{entry.name}</span>
                </Button>
              )}
            </li>
          ))}
        </ul>
      </section>
      {currentFile ? (
        <RemoteEditor
          key={documentId(checkoutId, currentFile)}
          checkoutId={checkoutId}
          path={currentFile}
        />
      ) : (
        <div className="grid place-items-center p-4 text-ui text-muted-foreground">
          {copy.selectFile}
        </div>
      )}
    </div>
  );
}

function RemoteEditor({
  checkoutId,
  path,
}: {
  checkoutId: string;
  path: string;
}) {
  const id = documentId(checkoutId, path);
  const entry = useRemoteStore((s) => s.documents[id]);

  if (entry?.phase === "error") {
    return (
      <div className="min-w-0">
        <RemoteProblem message={entry.error}>
          <Button
            size="xs"
            variant="outline"
            onClick={() =>
              void useRemoteStore.getState().openFile(checkoutId, path)
            }
          >
            {copy.retry}
          </Button>
        </RemoteProblem>
      </div>
    );
  }
  if (entry?.phase !== "ready") {
    return (
      <p role="status" className="px-3 py-2 text-ui text-muted-foreground">
        {copy.load}
      </p>
    );
  }
  return (
    <RemoteDocumentEditor
      checkoutId={checkoutId}
      path={path}
      doc={entry.data}
    />
  );
}

function RemoteDocumentEditor({
  checkoutId,
  path,
  doc,
}: {
  checkoutId: string;
  path: string;
  doc: RemoteDocument;
}) {
  const id = documentId(checkoutId, path);
  const [review, setReview] = useState(false);
  const [copied, setCopied] = useState(false);
  const dirty = doc.text !== doc.current.content;
  const conflict = doc.conflict === "unread" ? undefined : doc.conflict;
  const compare = review && conflict?.phase === "ready";
  const currentText = () => liveText(id) ?? doc.text;
  const save = (text: string) =>
    void useRemoteStore.getState().saveFile(checkoutId, path, text);

  return (
    <section className="flex min-h-0 min-w-0 flex-col">
      <header className="flex min-h-9 shrink-0 items-center gap-2 border-b border-hairline bg-sidebar px-3 py-1">
        <span
          title={path}
          className="min-w-0 flex-1 truncate text-ui font-medium"
        >
          {path}
        </span>
        <span role="status" className="text-meta text-muted-foreground">
          {doc.saving ? copy.saving : dirty ? copy.unsaved : copy.saved}
        </span>
        <TooltipIconButton
          label={copy.reloadFile}
          disabled={dirty || doc.saving || Boolean(doc.conflict)}
          onClick={() =>
            void useRemoteStore.getState().reloadFile(checkoutId, path)
          }
        >
          <ArrowsClockwiseIcon aria-hidden="true" />
        </TooltipIconButton>
        <Button
          size="xs"
          variant="outline"
          disabled={!dirty || doc.saving || Boolean(doc.conflict)}
          onClick={() => save(currentText())}
        >
          <FloppyDiskIcon aria-hidden="true" />
          {copy.save}
        </Button>
      </header>
      {doc.conflict && (
        <RemoteProblem
          message={conflict?.phase === "error" ? conflict.error : copy.conflict}
        >
          <Button
            size="xs"
            variant="outline"
            disabled={conflict?.phase === "loading"}
            onClick={() => {
              if (compare) {
                setReview(false);
                return;
              }
              setReview(true);
              void useRemoteStore.getState().compareFile(checkoutId, path);
            }}
          >
            {conflict?.phase === "loading"
              ? copy.load
              : compare
                ? copy.backToDraft
                : copy.review}
          </Button>
          <Button
            size="xs"
            variant="outline"
            onClick={() => {
              void navigator.clipboard.writeText(currentText()).then(
                () => setCopied(true),
                () => setCopied(false),
              );
            }}
          >
            {copied ? copy.copied : copy.copyDraft}
          </Button>
          {compare && (
            <ConfirmRemoteAction
              label={copy.useRemote}
              title={copy.useRemoteTitle}
              description={copy.useRemoteDescription}
              onAction={() => {
                useRemoteStore.getState().discardDraft(checkoutId, path);
                setReview(false);
              }}
            />
          )}
        </RemoteProblem>
      )}
      {doc.error && !doc.conflict && <RemoteProblem message={doc.error} />}
      <div className="min-h-0 flex-1 overflow-auto">
        {compare ? (
          <div className="flex h-full min-h-0 flex-col">
            <p className="px-3 py-1 text-meta text-muted-foreground">
              {copy.reviewSource}
            </p>
            <div className="min-h-0 flex-1">
              <DiffEditor
                path={path}
                languageName={languageNameFor(path)}
                original={conflict.data.content}
                modified={doc.text}
                mode="unified"
              />
            </div>
          </div>
        ) : (
          <CodeEditor
            key={doc.editorRevision}
            documentId={id}
            revision={doc.editorRevision}
            path={path}
            text={doc.text}
            languageName={languageNameFor(path)}
            onChange={() => {
              const text = liveText(id);
              if (text !== undefined)
                useRemoteStore.getState().typeFile(checkoutId, path, text);
            }}
            onSave={save}
            onAutosave={() => {}}
          />
        )}
      </div>
    </section>
  );
}
