import { CaretRightIcon, PencilSimpleIcon } from "@phosphor-icons/react";
import { useState } from "react";

import type { FileChange } from "@/bindings";
import { useEditorStore } from "@/editor/editor-store";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

import type { ChangedFile } from "./chat-transcript";
import { diffLines, type DiffLine } from "./line-diff";
import { Reveal } from "./Reveal";

// An edit is compared once, not on every piece of the answer that streams after it.
const compared = new WeakMap<FileChange, DiffLine[]>();

function linesOfEdit(edit: FileChange) {
  let lines = compared.get(edit);
  if (!lines) {
    lines = diffLines(edit.oldText ?? "", edit.newText);
    compared.set(edit, lines);
  }
  return lines;
}

function counts(edits: FileChange[]) {
  let added = 0;
  let removed = 0;
  for (const edit of edits)
    for (const { kind } of linesOfEdit(edit)) {
      if (kind === "add") added++;
      else if (kind === "del") removed++;
    }
  return { added, removed };
}

function Counts({ added, removed }: { added: number; removed: number }) {
  return (
    <span className="flex shrink-0 gap-1.5 font-mono text-meta tabular-nums">
      <span className="text-diff-added">+{added}</span>
      <span className="text-diff-removed">−{removed}</span>
    </span>
  );
}

/** What the agent just changed on disk, file by file. */
export function ChangedFiles({
  files,
  worktree,
}: {
  files: ChangedFile[];
  worktree: string;
}) {
  const totals = counts(files.flatMap((file) => file.edits));
  return (
    <div className="grid grid-cols-1 gap-0.5 rounded-lg bg-muted/40 p-1">
      {/* One file says it all in its own line. */}
      {files.length > 1 && (
        <p className="flex min-h-7 items-center gap-2 px-2 text-nested text-muted-foreground">
          <PencilSimpleIcon aria-hidden className="size-3.5 shrink-0" />
          <span className="flex-1">{copy.chat.changedFiles(files.length)}</span>
          <Counts {...totals} />
        </p>
      )}
      {files.map((file) => (
        <File key={file.path} file={file} worktree={worktree} />
      ))}
    </div>
  );
}

function File({ file, worktree }: { file: ChangedFile; worktree: string }) {
  const [open, setOpen] = useState(false);
  // Kept while it closes, and not drawn before it is first asked for.
  const [seen, setSeen] = useState(false);
  const path = file.path.replaceAll("\\", "/");
  const root = `${worktree.replaceAll("\\", "/")}/`;
  const name = path.startsWith(root) ? path.slice(root.length) : path;
  const inside = !name.startsWith("/") && !/^[a-z]:/i.test(name);
  return (
    <div className="grid grid-cols-1">
      <div className="flex min-w-0 items-center rounded-md hover:bg-muted">
        <PencilSimpleIcon
          aria-hidden
          className="ml-2 size-3.5 shrink-0 text-muted-foreground"
        />
        <button
          type="button"
          disabled={!inside}
          title={copy.chat.openFile(name)}
          onClick={() =>
            void useEditorStore.getState().open(worktree, name, {
              preview: true,
            })
          }
          className="ml-1 min-h-7 min-w-0 truncate rounded-md px-1 text-left font-mono text-nested outline-none enabled:hover:underline focus-visible:ring-2 focus-visible:ring-ring"
        >
          {name}
        </button>
        <button
          type="button"
          aria-expanded={open}
          aria-label={copy.chat.showDiff(name)}
          onClick={() => {
            setSeen(true);
            setOpen(!open);
          }}
          className="flex min-h-7 flex-1 shrink-0 items-center justify-end gap-2 rounded-md px-2 outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <Counts {...counts(file.edits)} />
          <CaretRightIcon
            aria-hidden
            className={cn(
              "size-3 shrink-0 text-muted-foreground transition-transform motion-reduce:transition-none",
              open && "rotate-90",
            )}
          />
        </button>
      </div>
      <Reveal open={open}>
        {seen && (
          <div
            tabIndex={0}
            className="m-1 max-h-72 overflow-auto rounded-md bg-background py-1 font-mono text-nested"
          >
            {file.edits.map((edit, index) => (
              <pre
                key={index}
                className={cn("w-max min-w-full", index && "mt-2")}
              >
                {linesOfEdit(edit).map((line, at) => (
                  <div
                    key={at}
                    className={cn(
                      "px-2",
                      line.kind === "add" && "bg-diff-added/10",
                      line.kind === "del" && "bg-diff-removed/10",
                    )}
                  >
                    {line.kind === "add"
                      ? "+"
                      : line.kind === "del"
                        ? "−"
                        : " "}{" "}
                    {line.text}
                  </div>
                ))}
              </pre>
            ))}
          </div>
        )}
      </Reveal>
    </div>
  );
}
