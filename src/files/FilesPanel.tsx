import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import {
  ArrowsClockwiseIcon,
  ArrowsInSimpleIcon,
  CrosshairIcon,
  DotsThreeIcon,
  EyeIcon,
  FunnelSimpleIcon,
  GitBranchIcon,
  PlusIcon,
  XIcon,
} from "@phosphor-icons/react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { SidebarSearch } from "@/components/SidebarSearch";
import {
  DropdownMenu,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuCheckboxItem,
} from "@/components/ui/dropdown-menu";
import { FilterStrip } from "@/components/SegmentedControl";
import { commands, type FileMatch } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";
import { errorMessage } from "@/lib/error-message";
import {
  CreatePathDialog,
  DeleteFileDialog,
  SendPathDialog,
} from "@/files/FilePanelDialogs";
import { ScrollArea } from "@/components/ui/scroll-area";
import { changeMarks } from "@/changes/change-marks";
import { useChangesStore } from "@/changes/changes-store";
import { useBrowserStore } from "@/browser/browser-store";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import {
  editorFilePath,
  openWorkingDiff,
  useEditorStore,
} from "@/editor/editor-store";
import { useExplorerStore } from "@/files/explorer-store";
import { FileRow } from "@/files/FileRow";
import { resultTree, visibleRows, type EntryRow } from "@/files/file-tree-rows";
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
      className="mt-2 min-h-0 flex-1 overflow-y-auto [scrollbar-width:thin]"
    >
      {children}
    </div>
  ) : (
    <ScrollArea className="mt-2 min-h-0 flex-1">{children}</ScrollArea>
  );
}

const NO_MATCHES: FileMatch[] = [];
type FilesView = "all" | "changed" | "untracked";
const hiddenPath = (path: string) =>
  path.split("/").some((name) => name.startsWith("."));

/** Shared by the standalone explorer and the floating Files header. */
export function FilesPanelActions() {
  const path = useSelectedWorktree()?.worktree.path;
  const loading = useExplorerStore((state) =>
    path ? state.trees[path]?.directories[""]?.status === "loading" : false,
  );
  const active = useEditorStore((state) => {
    const id = path ? state.active[path] : null;
    return path
      ? state.files[path]?.find((entry) => entry.path === id)
      : undefined;
  });
  if (!path) return null;

  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <TooltipIconButton label={copy.files.newPath}>
            <PlusIcon />
          </TooltipIconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem
            onSelect={() =>
              useExplorerStore
                .getState()
                .requestCreate({ worktree: path, directory: "", folder: false })
            }
          >
            {copy.files.newFile}
          </DropdownMenuItem>
          <DropdownMenuItem
            onSelect={() =>
              useExplorerStore
                .getState()
                .requestCreate({ worktree: path, directory: "", folder: true })
            }
          >
            {copy.files.newFolder}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <TooltipIconButton label={copy.files.moreActions}>
            <DotsThreeIcon />
          </TooltipIconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="min-w-44">
          <DropdownMenuItem
            disabled={!active}
            onSelect={() => {
              if (active)
                void useExplorerStore
                  .getState()
                  .reveal(path, editorFilePath(active));
            }}
          >
            <CrosshairIcon />
            {copy.files.reveal}
          </DropdownMenuItem>
          <DropdownMenuItem
            onSelect={() => void useExplorerStore.getState().refresh(path)}
          >
            <ArrowsClockwiseIcon className={cn(loading && "animate-spin")} />
            {copy.files.refresh}
          </DropdownMenuItem>
          <DropdownMenuItem
            onSelect={() => useExplorerStore.getState().collapseAll(path)}
          >
            <ArrowsInSimpleIcon />
            {copy.files.collapseAll}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </>
  );
}

/** The files of the selected worktree, as a tree that loads folders when they are opened. */
export function FilesPanel({ embedded = false }: { embedded?: boolean }) {
  const key = useSelectedWorktree()?.worktree.path;
  return <WorktreeFilesPanel embedded={embedded} key={key} />;
}

function WorktreeFilesPanel({ embedded }: { embedded: boolean }) {
  const selectedWorktree = useSelectedWorktree();
  const worktreePath = selectedWorktree?.worktree.path ?? null;
  const tree = useExplorerStore((state) =>
    worktreePath ? state.trees[worktreePath] : undefined,
  );
  const changedFiles = useChangesStore((state) =>
    worktreePath ? state.byWorktree[worktreePath]?.files : undefined,
  );
  const active = useEditorStore((state) => {
    const id = worktreePath ? state.active[worktreePath] : null;
    const file = worktreePath
      ? state.files[worktreePath]?.find((entry) => entry.path === id)
      : null;
    return file ? editorFilePath(file) : null;
  });
  const createRequest = useExplorerStore((state) => state.createRequest);
  const [view, setView] = useState<FilesView>("all");
  const [showIgnored, setShowIgnored] = useState(false);
  const [showHidden, setShowHidden] = useState(true);
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState("");
  const searchRef = useRef<HTMLInputElement>(null);
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [send, setSend] = useState<{ worktree: string; path: string } | null>(
    null,
  );
  const [rename, setRename] = useState<string | null>(null);
  const [remove, setRemove] = useState<string | null>(null);
  const [search, setSearch] = useState<{
    worktree: string;
    matches: FileMatch[];
    error: string | null;
  } | null>(null);
  const searching = Boolean(query.trim() || scope);
  const store = useExplorerStore.getState();
  const changes = useMemo(
    () =>
      (changedFiles ?? []).filter(
        (file) =>
          file.unstaged !== "deleted" &&
          !(file.staged === "deleted" && !file.unstaged) &&
          (showHidden || !hiddenPath(file.path)),
      ),
    [changedFiles, showHidden],
  );
  const untracked = useMemo(
    () => changes.filter((file) => file.unstaged === "untracked"),
    [changes],
  );
  const allowed = useMemo(
    () =>
      new Set(
        (view === "untracked" ? untracked : changes).map((file) => file.path),
      ),
    [view, changes, untracked],
  );
  const results = useMemo(() => {
    if (searching) {
      const found =
        search?.worktree === worktreePath ? search.matches : NO_MATCHES;
      return view === "all"
        ? found
        : found.filter((file) => allowed.has(file.path));
    }
    if (view === "all") return null;
    return (view === "untracked" ? untracked : changes).map(({ path }) => ({
      path,
      ignored: false,
    }));
  }, [searching, search, view, allowed, changes, untracked, worktreePath]);
  const rows = useMemo(
    () =>
      results
        ? visibleRows(resultTree(results, collapsed))
        : tree
          ? visibleRows(
              tree,
              (entry) =>
                (showIgnored || !entry.ignored) &&
                (showHidden || !entry.name.startsWith(".")),
            )
          : [],
    [results, collapsed, tree, showIgnored, showHidden],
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

  useEffect(() => {
    if (!worktreePath || !searching) return;
    let current = true;
    const id = setTimeout(() => {
      void unwrap(
        commands.searchWorktreeFiles(
          worktreePath,
          scope,
          query,
          showIgnored,
          showHidden,
        ),
      )
        .then((matches) => {
          if (current)
            setSearch({ worktree: worktreePath, matches, error: null });
        })
        .catch((error: unknown) => {
          if (current)
            setSearch({
              worktree: worktreePath,
              matches: [],
              error: errorMessage(error),
            });
        });
    }, 180);
    return () => {
      current = false;
      clearTimeout(id);
    };
  }, [
    query,
    scope,
    showIgnored,
    showHidden,
    searching,
    worktreePath,
    changedFiles,
  ]);

  const focusAfter = useRef<string | null>(null);
  useEffect(() => {
    if (!worktreePath) return;
    return useExplorerStore.subscribe((state, previous) => {
      if (state.reveals[worktreePath] === previous.reveals[worktreePath])
        return;
      const selectedTree = state.trees[worktreePath];
      const selected = selectedTree?.selected;
      if (!selectedTree || !selected) return;
      focusAfter.current = selected;
      setQuery("");
      setScope("");
      setView("all");
      if (hiddenPath(selected)) setShowHidden(true);
      const components = selected.split("/");
      if (
        components.some((name, index) =>
          selectedTree.directories[
            components.slice(0, index).join("/")
          ]?.entries.some((entry) => entry.name === name && entry.ignored),
        )
      )
        setShowIgnored(true);
    });
  }, [worktreePath]);
  useEffect(() => {
    if (!focusAfter.current || results) return;
    const index = rows.findIndex((row) => row.path === focusAfter.current);
    if (index < 0) return;
    scrollRowIntoView(viewport, index);
    focusRow(treeElement, focusAfter.current);
    focusAfter.current = null;
  }, [rows, viewport, results, treeElement]);

  useEffect(() => {
    const focusSearch = (event: globalThis.KeyboardEvent) => {
      const input = searchRef.current;
      if (
        !(event.metaKey || event.ctrlKey) ||
        event.altKey ||
        event.shiftKey ||
        event.key.toLowerCase() !== "p" ||
        !input?.getClientRects().length ||
        input.closest("[inert]") ||
        (event.target instanceof Element && event.target.closest(".xterm"))
      )
        return;
      event.preventDefault();
      input.focus();
      input.select();
    };
    window.addEventListener("keydown", focusSearch);
    return () => window.removeEventListener("keydown", focusSearch);
  }, []);

  function changeQuery(value: string) {
    setSearch(null);
    setQuery(value);
    setCollapsed(new Set());
  }
  function changeScope(value: string) {
    setSearch(null);
    setScope(value);
    setCollapsed(new Set());
  }

  if (!selectedWorktree || !worktreePath) {
    return (
      <p className="px-3 py-3 text-ui text-muted-foreground">
        {copy.files.noWorktree}
      </p>
    );
  }

  const path = worktreePath;
  const entries = rows.filter((row): row is EntryRow => row.type === "entry");
  const root = tree?.directories[""];
  const selectedPath = tree?.selected ?? null;
  // Exactly one row takes the Tab key: the selected one, else the first.
  const tabStop = entries.some((row) => row.path === selectedPath)
    ? selectedPath
    : (entries[0]?.path ?? null);

  const activate = (row: EntryRow) => {
    store.select(path, row.path);
    if (row.isDirectory) toggleFolder(row);
    else openFile(row, true);
  };

  const toggleFolder = (row: EntryRow) => {
    if (!results) {
      void store.toggle(path, row.path);
      return;
    }
    setCollapsed((previous) => {
      const next = new Set(previous);
      if (next.has(row.path)) next.delete(row.path);
      else next.add(row.path);
      return next;
    });
  };

  const openFile = (row: EntryRow, preview = false) => {
    if (row.isDirectory) return;
    useBrowserStore.getState().setOpen(false);
    useRightPanelStore.getState().expandSection(null);
    void useEditorStore
      .getState()
      .open(path, row.path, { view: "edit", preview });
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
    const index = entries.findIndex(
      (row) => row.path === (tabStop ?? selectedPath),
    );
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
          toggleFolder(current);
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
          toggleFolder(current);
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
        if (current.isDirectory) toggleFolder(current);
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

      <div className="flex shrink-0 items-center gap-1 px-3 pt-2 pb-1">
        <SidebarSearch
          ref={searchRef}
          aria-label={copy.files.search}
          placeholder={copy.files.search}
          value={query}
          onChange={(event) => changeQuery(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape" && query) {
              event.stopPropagation();
              changeQuery("");
            }
          }}
        />
        {embedded && <FilesPanelActions />}
      </div>
      {scope && (
        <div className="flex items-center justify-between gap-2 px-3 py-1 text-meta text-muted-foreground">
          <span className="truncate">{copy.files.scoped(scope)}</span>
          <TooltipIconButton
            label={copy.files.clearScope}
            onClick={() => changeScope("")}
          >
            <XIcon />
          </TooltipIconButton>
        </div>
      )}
      <div className="flex shrink-0 items-end">
        <div className="min-w-0 flex-1">
          <FilterStrip
            className="gap-1.5 overflow-x-auto whitespace-nowrap [scrollbar-width:none] [&>button]:mb-0"
            label={copy.files.views.label}
            options={[
              { value: "all", label: copy.files.views.all },
              {
                value: "changed",
                label: `${copy.files.views.changed} ${changes.length}`,
              },
              {
                value: "untracked",
                label: `${copy.files.views.untracked} ${untracked.length}`,
              },
            ]}
            value={view}
            onChange={(next) => {
              setView(next);
              setCollapsed(new Set());
            }}
          />
        </div>
        <div className="flex h-8 shrink-0 items-center border-b border-hairline pr-2">
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <TooltipIconButton label={copy.files.visibility}>
                <FunnelSimpleIcon
                  className={cn((showIgnored || !showHidden) && "text-agent")}
                />
              </TooltipIconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent
              align="end"
              className="w-max min-w-44 max-w-[calc(100vw-1rem)]"
            >
              <DropdownMenuCheckboxItem
                className="min-h-8 gap-2 px-2 pr-8"
                checked={showIgnored}
                onCheckedChange={(checked) => {
                  setSearch(null);
                  setShowIgnored(checked);
                }}
              >
                <GitBranchIcon aria-hidden className="text-muted-foreground" />
                {copy.files.showIgnored}
              </DropdownMenuCheckboxItem>
              <DropdownMenuCheckboxItem
                className="min-h-8 gap-2 px-2 pr-8"
                checked={showHidden}
                onCheckedChange={(checked) => {
                  setSearch(null);
                  setShowHidden(checked);
                }}
              >
                <EyeIcon aria-hidden className="text-muted-foreground" />
                {copy.files.showHidden}
              </DropdownMenuCheckboxItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </div>

      {searching && search?.worktree !== path ? (
        <p className="px-3 py-3 text-ui text-muted-foreground" aria-busy="true">
          {copy.files.loading}
        </p>
      ) : searching && search?.error ? (
        <p role="alert" className="px-3 py-3 text-ui text-destructive">
          {copy.files.searchFailed}: {search.error}
        </p>
      ) : results?.length === 0 ? (
        <p className="px-3 py-3 text-ui text-muted-foreground">
          {copy.files.searchEmpty}
        </p>
      ) : !results && root?.status === "error" && root.entries.length === 0 ? (
        <div className="px-3 py-3" role="alert">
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
      ) : !results && loadingFirstTime ? (
        <p className="px-3 py-3 text-ui text-muted-foreground" aria-busy="true">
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
                        active={row.path === active}
                        onSelect={() => store.select(path, row.path)}
                        onPin={() => openFile(row)}
                        onDiff={() =>
                          void openWorkingDiff(
                            path,
                            row.path,
                            changedFiles?.find((file) => file.path === row.path)
                              ?.originalPath,
                          )
                        }
                        onNew={(folder) =>
                          store.requestCreate({
                            worktree: path,
                            directory: row.path,
                            folder,
                          })
                        }
                        onSearch={() => {
                          changeScope(row.path);
                          searchRef.current?.focus();
                        }}
                        onRename={() => setRename(row.path)}
                        onDelete={() => setRemove(row.path)}
                        onSend={() =>
                          setSend({ worktree: path, path: row.path })
                        }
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
          {results && (
            <p className="border-t border-hairline px-3 py-2.5 text-meta text-muted-foreground">
              {results.length >= 250
                ? copy.files.limitedSearch
                : copy.files.details(results.length)}
            </p>
          )}
        </TreeScroller>
      )}
      {createRequest?.worktree === path && (
        <CreatePathDialog
          key={`${path}:${createRequest.directory}:${createRequest.folder}`}
          {...createRequest}
          close={() => store.requestCreate(null)}
          created={(created, folder) => {
            void store.reveal(path, created);
            if (!folder) {
              useBrowserStore.getState().setOpen(false);
              useRightPanelStore.getState().expandSection(null);
              void useEditorStore
                .getState()
                .open(path, created, { view: "edit" });
            }
          }}
        />
      )}
      {rename && (
        <CreatePathDialog
          key={rename}
          worktree={path}
          directory={rename.split("/").slice(0, -1).join("/")}
          folder={false}
          rename={rename}
          close={() => setRename(null)}
          created={(newPath) => {
            const editor = useEditorStore.getState();
            if (
              newPath !== rename &&
              editor.files[path]?.some((file) => file.path === rename)
            ) {
              editor.close(path, rename);
              void editor.open(path, newPath, { view: "edit" });
            }
            void store.reveal(path, newPath);
          }}
        />
      )}
      {remove && (
        <DeleteFileDialog
          key={remove}
          worktree={path}
          path={remove}
          close={() => setRemove(null)}
          deleted={(deleted) => {
            const editor = useEditorStore.getState();
            for (const file of editor.files[path] ?? []) {
              if (!file.commit && editorFilePath(file) === deleted)
                editor.close(path, file.path);
            }
            if (store.trees[path]?.selected === deleted)
              store.select(path, null);
            setSearch((current) =>
              current?.worktree === path
                ? {
                    ...current,
                    matches: current.matches.filter(
                      (file) => file.path !== deleted,
                    ),
                  }
                : current,
            );
            void store.refresh(path);
            void useChangesStore.getState().refresh(path);
          }}
        />
      )}
      {send?.worktree === path && (
        <SendPathDialog {...send} close={() => setSend(null)} />
      )}
    </div>
  );
}
