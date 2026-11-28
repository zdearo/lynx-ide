import { useEffect, useState } from "react";

import {
  commands,
  type PullRequestFile,
  type PullRequestFilePage,
} from "@/bindings";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

interface FileList {
  files: PullRequestFile[];
  nextPage: number | null;
}

const text = copy.pullRequest.files;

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
        <div className="grid min-w-0 grid-cols-1 gap-2 lg:grid-cols-[minmax(10rem,15rem)_minmax(0,1fr)]">
          <ul className="max-h-60 min-w-0 overflow-auto rounded-md border border-hairline">
            {list.files.map((item) => (
              <li
                key={item.filename}
                className="border-b border-hairline last:border-b-0"
              >
                <button
                  type="button"
                  aria-current={item === file ? "true" : undefined}
                  title={item.filename}
                  className={cn(
                    "flex w-full min-w-0 items-center gap-2 px-2 py-1.5 text-left text-nested focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring",
                    item === file
                      ? "bg-sidebar-accent text-foreground"
                      : "text-muted-foreground hover:bg-sidebar-accent/60",
                  )}
                  onClick={() => setSelected(item.filename)}
                >
                  <span className="min-w-0 flex-1 truncate">
                    {item.filename}
                  </span>
                  <span className="shrink-0 text-diff-added">
                    +{item.additions}
                  </span>
                  <span className="shrink-0 text-diff-removed">
                    −{item.deletions}
                  </span>
                </button>
              </li>
            ))}
          </ul>
          <div className="min-w-0 rounded-md border border-hairline">
            <h4
              className="truncate border-b border-hairline px-2 py-1.5 text-nested"
              title={file.filename}
            >
              {file.filename}
            </h4>
            {file.patch ? (
              <pre
                tabIndex={0}
                aria-label={text.patch}
                className="max-h-[55vh] overflow-auto py-1 font-mono text-meta"
              >
                {file.patch.split("\n").map((line, index) => (
                  <span
                    key={index}
                    className={cn(
                      "block min-w-max px-2",
                      line.startsWith("+") &&
                        "bg-diff-added/10 text-diff-added",
                      line.startsWith("-") &&
                        "bg-diff-removed/10 text-diff-removed",
                      line.startsWith("@@") && "text-muted-foreground",
                    )}
                  >
                    {line}
                    {"\n"}
                  </span>
                ))}
              </pre>
            ) : (
              <p className="px-2 py-2 text-nested text-muted-foreground">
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
      {!busy && !error && file && list.nextPage !== null && (
        <Button
          size="sm"
          variant="outline"
          onClick={() => {
            if (list.nextPage !== null) requestPage(list.nextPage);
          }}
        >
          {text.more}
        </Button>
      )}
    </section>
  );
}
