import {
  useEffect,
  useMemo,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { ArrowsClockwiseIcon, ArrowsInSimpleIcon } from "@phosphor-icons/react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { changeMarks } from "@/changes/change-marks";
import { useChangesRefresh } from "@/changes/use-changes-refresh";
import { useChangesStore } from "@/changes/changes-store";
import { useBrowserStore } from "@/browser/browser-store";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { useEditorStore } from "@/editor/editor-store";
import { useExplorerStore } from "@/files/explorer-store";
import { FileRow } from "@/files/FileRow";
import { visibleRows, type EntryRow } from "@/files/file-tree-rows";
import {
  indexesToDraw,
  ROW_HEIGHT,
  scrollRowIntoView,
  useScrollWindow,
  windowRange,
} from "@/files/windowed-rows";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";
import { useSelectedWorktree } from "@/workspace/worktrees/use-selected-worktree";
import { worktreeLabel } from "@/workspace/worktrees/worktree-label";

/** Moves keyboard focus to a row once React has drawn it. */
function focusRow(container: HTMLElement | null, path: string) {
  requestAnimationFrame(() => {
    const rows = container?.querySelectorAll<HTMLElement>("[data-tree-path]");
    rows?.forEach((row) => {
      if (row.dataset.treePath === path) row.focus();
    });
  });
}

/**
 * The box the tree scrolls in. Embedded in the side panel it is a plain box, so the panel's flex layout sizes it and the
 * rows keep their window; elsewhere it is the overlay ScrollArea, as before.
 */
function TreeScroller({
  embedded,
  scrollerRef,
  children,
}: {
  embedded: boolean;
  scrollerRef: (element: HTMLDivElement | null) => void;
  children: ReactNode;
}) {
  return embedded ? (
    <div
      ref={scrollerRef}
      className="min-h-0 flex-1 overflow-y-auto [scrollbar-width:thin]"
    >
      {children}
    </div>
  ) : (
    <ScrollArea className="min-h-0 flex-1">{children}</ScrollArea>
  );
}

/** Shared by the standalone explorer and the floating Files header. */
export function FilesPanelActions() {
  const path = useSelectedWorktree()?.worktree.path;
  const loading = useExplorerStore((state) =>
    path ? state.trees[path]?.directories[""]?.status === "loading" : false,
  );
  if (!path) return null;

  return (
    <>
      <TooltipIconButton
        label={copy.files.refresh}
        onClick={() => void useExplorerStore.getState().refresh(path)}
      >
        <ArrowsClockwiseIcon className={cn(loading && "animate-spin")} />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.files.collapseAll}
        onClick={() => useExplorerStore.getState().collapseAll(path)}
      >
        <ArrowsInSimpleIcon />
      </TooltipIconButton>
    </>
  );
}

/** The files of the selected worktree, as a tree that loads folders when they are opened. */
export function FilesPanel({ embedded = false }: { embedded?: boolean }) {
  const selectedWorktree = useSelectedWorktree();
  const worktreePath = selectedWorktree?.worktree.path ?? null;
  const tree = useExplorerStore((state) =>
    worktreePath ? state.trees[worktreePath] : undefined,
  );
  const changedFiles = useChangesStore((state) =>
    worktreePath ? state.byWorktree[worktreePath]?.files : undefined,
  );
  const marks = useMemo(() => changeMarks(changedFiles ?? []), [changedFiles]);
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const [treeElement, setTreeElement] = useState<HTMLDivElement | null>(null);
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  // The scroll box is the list's own box when embedded, else the ScrollArea's viewport around the tree.
  const viewport = embedded
    ? scroller
    : (treeElement?.closest<HTMLElement>(
        '[data-slot="scroll-area-viewport"]',
      ) ?? null);
  const scrollWindow = useScrollWindow(viewport);

  useEffect(() => {
    if (worktreePath) void useExplorerStore.getState().load(worktreePath, "");
  }, [worktreePath]);
  useChangesRefresh(worktreePath);

  if (!selectedWorktree || !worktreePath) {
    return (
      <p className="px-3 pt-2 text-ui text-muted-foreground">
        {copy.files.noWorktree}
      </p>
    );
  }

  const path = worktreePath;
  const store = useExplorerStore.getState();
  const rows = tree ? visibleRows(tree) : [];
  const entries = rows.filter((row): row is EntryRow => row.type === "entry");
  const root = tree?.directories[""];
  const selectedPath = tree?.selected ?? null;
  // Exactly one row takes the Tab key: the selected one, else the first.
  const tabStop = entries.some((row) => row.path === selectedPath)
    ? selectedPath
    : (entries[0]?.path ?? null);

  const activate = (row: EntryRow) => {
    store.select(path, row.path);
    if (row.isDirectory) void store.toggle(path, row.path);
  };

  const openFile = (row: EntryRow) => {
    if (row.isDirectory) return;
    useBrowserStore.getState().setOpen(false);
    useRightPanelStore.getState().expandSection(null);
    void useEditorStore.getState().open(path, row.path);
  };

  const moveTo = (row: EntryRow | undefined) => {
    if (!row) return;
    store.select(path, row.path);
    // The row may be outside the window, so it is brought into view before it can take focus.
    scrollRowIntoView(
      viewport,
      rows.findIndex((candidate) => candidate.path === row.path),
    );
    focusRow(treeElement, row.path);
  };

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const index = entries.findIndex((row) => row.path === selectedPath);
    const current = entries[index];
    if (!current) return;

    switch (event.key) {
      case "ArrowDown":
        moveTo(entries[Math.min(entries.length - 1, index + 1)]);
        break;
      case "ArrowUp":
        moveTo(entries[Math.max(0, index - 1)]);
        break;
      case "Home":
        moveTo(entries[0]);
        break;
      case "End":
        moveTo(entries.at(-1));
        break;
      case "ArrowRight":
        if (current.isDirectory && !current.expanded) {
          void store.toggle(path, current.path);
        } else if (current.isDirectory) {
          moveTo(
            entries[index + 1]?.depth === current.depth + 1
              ? entries[index + 1]
              : undefined,
          );
        }
        break;
      case "ArrowLeft":
        if (current.isDirectory && current.expanded) {
          void store.toggle(path, current.path);
        } else {
          // Up to the folder that holds this row.
          const parent = [...entries.slice(0, index)]
            .reverse()
            .find((row) => row.depth === current.depth - 1);
          moveTo(parent);
        }
        break;
      case "Enter":
      case " ":
        if (current.isDirectory) void store.toggle(path, current.path);
        else openFile(current);
        break;
      case "ContextMenu":
        setMenuFor(current.path);
        break;
      case "F10":
        if (event.shiftKey) setMenuFor(current.path);
        else return;
        break;
      default:
        return;
    }
    event.preventDefault();
  }

  const loadingFirstTime =
    !root || (root.status === "loading" && root.entries.length === 0);

  return (
    <div
      className={cn("flex flex-col", embedded ? "min-h-0 flex-1" : "h-full")}
    >
      {!embedded && (
        <div className="flex h-8 shrink-0 items-center justify-between pr-1.5 pl-3">
          <h2 className="min-w-0 truncate text-xs font-medium text-muted-foreground">
            {copy.files.title}
            <span className="font-normal">
              {" "}
              · {worktreeLabel(selectedWorktree.worktree).text}
            </span>
          </h2>
          <div className="ml-auto flex items-center">
            <FilesPanelActions />
          </div>
        </div>
      )}

      {root?.status === "error" && root.entries.length === 0 ? (
        <div className="px-3 pt-1" role="alert">
          <p className="text-ui text-destructive">{copy.files.loadFailed}</p>
          <p className="mt-1 text-meta break-words text-muted-foreground">
            {root.error}
          </p>
          <Button
            variant="outline"
            size="sm"
            className="mt-2"
            onClick={() => void store.load(path, "")}
          >
            {copy.files.retry}
          </Button>
        </div>
      ) : loadingFirstTime ? (
        <p className="px-3 pt-1 text-ui text-muted-foreground" aria-busy="true">
          {copy.files.loading}
        </p>
      ) : (
        <TreeScroller embedded={embedded} scrollerRef={setScroller}>
          <div
            ref={setTreeElement}
            role="tree"
            aria-label={copy.files.tree}
            onKeyDown={onKeyDown}
            className="px-1.5 pb-2"
          >
            <div
              role="none"
              className="relative"
              style={{ height: rows.length * ROW_HEIGHT }}
            >
              {indexesToDraw(
                windowRange(scrollWindow, rows.length),
                rows.findIndex((row) => row.path === tabStop),
              ).map((index) => {
                const row = rows[index];
                return (
                  <div
                    key={row.path}
                    role="none"
                    className="absolute inset-x-0"
                    style={{ top: index * ROW_HEIGHT }}
                  >
                    {row.type === "entry" ? (
                      <FileRow
                        row={row}
                        embedded={embedded}
                        worktreePath={path}
                        selected={row.path === selectedPath}
                        change={marks.files.get(row.path)}
                        containsChanges={
                          row.isDirectory && marks.folders.has(row.path)
                        }
                        focusable={row.path === tabStop}
                        menuOpen={menuFor === row.path}
                        onMenuOpenChange={(open) =>
                          setMenuFor(open ? row.path : null)
                        }
                        onActivate={() => activate(row)}
                        onOpen={() => openFile(row)}
                      />
                    ) : (
                      <p
                        role="none"
                        style={{ paddingLeft: 6 + row.depth * 12 + 20 }}
                        className={cn(
                          "h-6 truncate pr-2 text-meta leading-6",
                          row.kind === "error"
                            ? "text-destructive"
                            : "text-muted-foreground",
                        )}
                      >
                        {row.text}
                      </p>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        </TreeScroller>
      )}
    </div>
  );
}
