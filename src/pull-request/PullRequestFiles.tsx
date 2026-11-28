import { useEffect, useMemo, useState } from "react";
import { FileCodeIcon } from "@phosphor-icons/react";

import {
  commands,
  type PullRequestFile,
  type PullRequestFilePage,
} from "@/bindings";
import { PencilSimpleIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { useEditorStore } from "@/editor/editor-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { cn } from "@/lib/utils";
import { parsePatch, type PatchRow } from "@/pull-request/pull-request-patch";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { copy } from "@/ui-copy";

interface FileList {
  files: PullRequestFile[];
  nextPage: number | null;
}

const text = copy.pullRequest.files;

/** One line of the patch: its numbers on each side, then the code. */
function PatchLine({ row }: { row: PatchRow }) {
  if (row.kind === "hunk") {
    return (
      <div className="bg-sidebar-accent px-3 text-muted-foreground">
        {row.text}
      </div>
    );
  }
  if (row.kind === "note") {
    return <div className="px-3 text-muted-foreground italic">{row.text}</div>;
  }
  return (
    <div
      className={cn(
        "grid grid-cols-[2.625rem_2.625rem_1.5625rem_auto] pr-3",
        row.kind === "add" && "bg-diff-added/10 text-diff-added",
        row.kind === "del" && "bg-diff-removed/10 text-diff-removed",
      )}
    >
      <span className="px-2 text-right text-muted-foreground tabular-nums select-none">
        {row.oldLine ?? ""}
      </span>
      <span className="px-2 text-right text-muted-foreground tabular-nums select-none">
        {row.newLine ?? ""}
      </span>
      <span className="text-center select-none">
        {row.kind === "add" ? "+" : row.kind === "del" ? "−" : ""}
      </span>
      <span className="whitespace-pre">{row.text}</span>
    </div>
  );
}

export function PullRequestFiles({
  worktreePath,
  number,
  head,
}: {
  worktreePath: string;
  number: number;
  head: string;
}) {
  const [list, setList] = useState<FileList>({ files: [], nextPage: 1 });
  const [requestedPage, requestPage] = useState(1);
  const [attempt, retry] = useState(0);
  const [selected, setSelected] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [settledPage, setSettledPage] = useState(0);
  const busy = requestedPage !== settledPage && !error;
  const file =
    list.files.find((item) => item.filename === selected) ?? list.files[0];
  const patch = file?.patch ?? null;
  const rows = useMemo(() => (patch ? parsePatch(patch) : []), [patch]);

  useEffect(() => {
    let current = true;
    void unwrap(
      commands.getPullRequestFiles(worktreePath, number, head, requestedPage),
    )
      .then((page: PullRequestFilePage) => {
        if (!current) return;
        setList((previous) => ({
          files:
            requestedPage === 1
              ? page.files
              : [...previous.files, ...page.files],
          nextPage: page.nextPage,
        }));
        setSettledPage(requestedPage);
      })
      .catch((failure: unknown) => {
        if (current) setError(errorMessage(failure));
      });
    return () => {
      current = false;
    };
  }, [worktreePath, number, head, requestedPage, attempt]);

  // The editor is on screen only when the pull request view is closed.
  function openInEditor(name: string) {
    useRightPanelStore.getState().expandSection(null);
    void useEditorStore.getState().open(worktreePath, name, { view: "edit" });
  }

  return (
    <section
      aria-label={text.tab}
      aria-busy={busy}
      className="min-w-0 space-y-2"
    >
      {error && (
        <div role="alert" className="space-y-2 text-ui text-destructive">
          <p>{error}</p>
          <Button
            size="sm"
            variant="outline"
            onClick={() => {
              setError(null);
              retry((count) => count + 1);
            }}
          >
            {copy.pullRequest.retry}
          </Button>
        </div>
      )}
      {file && (
        // One surface with two sides: the files on the left, the diff of the chosen one on the right.
        <div className="grid min-h-[min(530px,62dvh)] min-w-0 grid-cols-1 overflow-hidden rounded-lg border border-hairline lg:grid-cols-[minmax(11rem,14.75rem)_minmax(0,1fr)]">
          <aside className="flex min-h-0 min-w-0 flex-col border-b border-hairline bg-sidebar lg:border-r lg:border-b-0">
            <h3 className="flex shrink-0 items-center justify-between gap-2 px-3 pt-2.5 pb-1.5 text-nested font-semibold">
              {text.heading}
              <span className="font-normal text-muted-foreground tabular-nums">
                {list.files.length}
              </span>
            </h3>
            <ul
              aria-label={text.heading}
              className="max-h-[min(14rem,40dvh)] min-h-0 flex-1 overflow-auto px-1.5 pb-1.5 lg:max-h-none"
            >
              {list.files.map((item) => {
                const slash = item.filename.lastIndexOf("/");
                const name =
                  slash >= 0 ? item.filename.slice(slash + 1) : item.filename;
                const folder = slash >= 0 ? item.filename.slice(0, slash) : "";
                // A removed file is not in the worktree any more, so there is nothing to open.
                const canOpen = item.status !== "removed";
                return (
                  <li key={item.filename} className="group/file relative">
                    <button
                      type="button"
                      aria-current={item === file ? "true" : undefined}
                      aria-label={`${item.filename} +${item.additions} −${item.deletions}`}
                      title={item.filename}
                      className={cn(
                        "flex h-11 w-full min-w-0 items-center gap-2 rounded-md pl-2 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring/60",
                        canOpen ? "pr-8" : "pr-2",
                        item === file
                          ? "bg-sidebar-accent text-foreground"
                          : "text-muted-foreground hover:bg-sidebar-accent/50",
                      )}
                      onClick={() => setSelected(item.filename)}
                    >
                      <FileCodeIcon
                        aria-hidden
                        weight="regular"
                        className="size-4 shrink-0"
                      />
                      <span className="grid min-w-0 flex-1 gap-0.5">
                        <span className="truncate text-nested font-medium text-foreground">
                          {name}
                        </span>
                        {folder && (
                          <span className="truncate text-meta text-muted-foreground">
                            {folder}
                          </span>
                        )}
                      </span>
                      <span className="shrink-0 text-meta text-diff-added tabular-nums">
                        +{item.additions}
                      </span>
                      <span className="shrink-0 text-meta text-diff-removed tabular-nums">
                        −{item.deletions}
                      </span>
                    </button>
                    {canOpen && (
                      // Only a line action: it shows with the pointer over the row or the keyboard on it.
                      <TooltipIconButton
                        label={text.open(item.filename)}
                        className="absolute top-1/2 right-1 size-6 -translate-y-1/2 opacity-0 group-focus-within/file:opacity-100 group-hover/file:opacity-100"
                        onClick={() => openInEditor(item.filename)}
                      >
                        <PencilSimpleIcon />
                      </TooltipIconButton>
                    )}
                  </li>
                );
              })}
            </ul>
            {!busy && !error && list.nextPage !== null && (
              <div className="px-1.5 pb-1.5">
                <Button
                  size="sm"
                  variant="outline"
                  className="w-full"
                  onClick={() => {
                    if (list.nextPage !== null) requestPage(list.nextPage);
                  }}
                >
                  {text.more}
                </Button>
              </div>
            )}
          </aside>

          <div className="flex min-h-0 min-w-0 flex-col">
            <div className="flex min-h-9 shrink-0 items-center justify-between gap-3 border-b border-hairline px-3 py-1.5">
              <strong
                className="min-w-0 truncate text-nested font-semibold"
                title={file.filename}
              >
                {file.filename}
              </strong>
              <span className="shrink-0 text-meta tabular-nums">
                <span className="text-diff-added">+{file.additions}</span>{" "}
                <span className="text-diff-removed">−{file.deletions}</span>
              </span>
            </div>
            {file.patch ? (
              <div
                role="region"
                tabIndex={0}
                aria-label={text.patch}
                className="min-h-0 flex-1 overflow-auto py-1 font-mono text-nested leading-[1.85]"
              >
                <div className="min-w-max">
                  {rows.map((row, index) => (
                    <PatchLine key={index} row={row} />
                  ))}
                </div>
              </div>
            ) : (
              <p className="px-3 py-2 text-nested text-muted-foreground">
                {text.noPatch}
              </p>
            )}
          </div>
        </div>
      )}
      {busy && <p className="text-ui text-muted-foreground">{text.loading}</p>}
      {!busy && !error && !file && (
        <p className="text-ui text-muted-foreground">{text.empty}</p>
      )}
    </section>
  );
}
