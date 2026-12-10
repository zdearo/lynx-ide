import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { PlusIcon } from "@/components/icons/line-icons";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

import { FilterStrip, type SegmentOption } from "@/components/SegmentedControl";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { SidebarSearch } from "@/components/SidebarSearch";
import { ScrollArea } from "@/components/ui/scroll-area";
import { useDialogStore } from "@/dialog-store";
import { useBrowserStore } from "@/browser/browser-store";
import { useEditorStore } from "@/editor/editor-store";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";
import {
  RemoteProjectRow,
  RemoteProjectTaskRow,
} from "@/remote/RemoteProjectRows";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import {
  remoteProjectMatches,
  remoteTaskMatches,
} from "@/remote/remote-project-state";
import { useRemoteShells } from "@/remote/remote-terminal";
import { remoteProjectCopy as remoteCopy } from "@/ui-copy/remote-project";
import { agentsByWorktree } from "@/workspace/projects/collapsed-summary";
import {
  activeRepoIds,
  onlyActive,
  type ProjectFilter,
  searchProjects,
} from "@/workspace/projects/project-filter";
import { useProjectFilterStore } from "@/workspace/projects/project-filter-store";
import {
  projectScopes,
  type ScopeId,
} from "@/workspace/projects/project-scopes";
import { WorkspaceSwitcher } from "@/workspace/projects/WorkspaceSwitcher";
import { ProjectTree } from "@/workspace/projects/ProjectTree";
import { useWorkspaceStore } from "@/workspace/workspace-store";

const scrollPositions = new Map<ScopeId, number>();

const FILTER_OPTIONS: readonly SegmentOption<ProjectFilter>[] = [
  { value: "all", label: copy.sidebar.filterAll },
  { value: "active", label: copy.sidebar.filterActive },
];

/** Moves focus between folder headers, repo headers and worktree rows with the arrow keys. */
function moveFocus(event: KeyboardEvent<HTMLElement>) {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const items = Array.from(
    event.currentTarget.querySelectorAll<HTMLElement>("[data-nav-item]"),
  );
  const current = items.indexOf(document.activeElement as HTMLElement);
  if (current === -1) return;

  event.preventDefault();
  const next = event.key === "ArrowDown" ? current + 1 : current - 1;
  items[Math.max(0, Math.min(items.length - 1, next))]?.focus();
}

export function ProjectsPanel({ onNavigate }: { onNavigate?: () => void }) {
  const repos = useWorkspaceStore((state) => state.repos);
  const folders = useWorkspaceStore((state) => state.folders);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const pending = useWorkspaceStore((state) => state.pending);
  const collapsedRepoIds = useWorkspaceStore((state) => state.collapsedRepoIds);
  const selectedPath = useWorkspaceStore((state) => state.selectedWorktreePath);
  const selectWorktree = useWorkspaceStore((state) => state.selectWorktree);
  const askAddProject = useDialogStore((state) => state.askAddProject);
  const sessions = useTerminalStore((state) => state.sessions);
  const agents = useMemo(() => agentsByWorktree(sessions), [sessions]);
  const remoteCheckouts = useRemoteStore((state) => state.checkouts);
  const remoteTasks = useRemoteProjectState((state) => state.tasks);
  const selectedRemote = useRemoteProjectState((state) => state.selectedId);
  const remoteShells = useRemoteShells((state) => state.status);
  useEffect(() => {
    void useRemoteStore.getState().load();
  }, []);
  const loaded = useWorkspaceStore((state) => state.loaded);
  const activeId = useWorkspaceStore((state) => state.activeWorkspaceId);
  const switchWorkspace = useWorkspaceStore((state) => state.switchWorkspace);
  const askFolderDialog = useDialogStore((state) => state.askFolderDialog);
  const index = useMemo(() => projectScopes(folders, repos), [folders, repos]);
  const active = index.byId.get(activeId) ?? index.scopes[0];
  const attention = useMemo(() => {
    const result = new Set<ScopeId>();
    for (const [repoId, id] of index.byRepo) {
      if (worktrees[repoId]?.some(({ path }) => agents.get(path)?.needingYou))
        result.add(id);
    }
    return result;
  }, [index, worktrees, agents]);
  const importedEntries = remoteCheckouts.filter(
    (entry) => !entry.linkedRepoId || !index.byRepo.has(entry.linkedRepoId),
  );
  const detachedTasks = remoteTasks.filter(
    (task) =>
      task.request.kind !== "worktree" ||
      !index.byRepo.has(task.request.repoId),
  );
  const scopeOf = (scope: ScopeId) => (index.byId.has(scope) ? scope : null);
  const taskScope = (task: (typeof detachedTasks)[number]) =>
    scopeOf(task.request.kind === "worktree" ? null : task.request.scopeId);
  const unassigned = index.byId.get(null);
  const showUnassigned =
    unassigned &&
    (importedEntries.some((entry) => scopeOf(entry.scopeId ?? null) === null) ||
      detachedTasks.some((task) => taskScope(task) === null));
  const options = [
    ...new Set([
      ...index.scopes,
      active,
      ...(showUnassigned ? [unassigned] : []),
    ]),
  ];
  const filter = useProjectFilterStore((state) => state.filter);
  const shown = useMemo(
    () =>
      filter === "active"
        ? onlyActive(
            active.nodes,
            new Set([
              ...activeRepoIds(active.repos, worktrees, sessions),
              ...remoteCheckouts.flatMap((entry) =>
                entry.linkedRepoId &&
                remoteShells[entry.id]?.phase === "connected"
                  ? [entry.linkedRepoId]
                  : [],
              ),
              ...remoteTasks.flatMap((task) =>
                task.request.kind === "worktree" ? [task.request.repoId] : [],
              ),
            ]),
          )
        : active.nodes,
    [
      active,
      worktrees,
      sessions,
      filter,
      remoteCheckouts,
      remoteShells,
      remoteTasks,
    ],
  );
  const [search, setSearch] = useState<{ id: ScopeId; text: string }>({
    id: activeId,
    text: "",
  });
  const query = search.id === activeId ? search.text : "";
  const setQuery = (text: string) => setSearch({ id: activeId, text });
  const searched = useMemo(
    () =>
      searchProjects(
        shown,
        worktrees,
        query,
        new Set([
          ...remoteCheckouts.flatMap((entry) =>
            entry.linkedRepoId && remoteProjectMatches(entry, query)
              ? [entry.linkedRepoId]
              : [],
          ),
          ...remoteTasks.flatMap((task) =>
            task.request.kind === "worktree" && remoteTaskMatches(task, query)
              ? [task.request.repoId]
              : [],
          ),
        ]),
      ),
    [shown, worktrees, query, remoteCheckouts, remoteTasks],
  );
  const scopeImports = importedEntries.filter(
    (entry) => scopeOf(entry.scopeId ?? null) === activeId,
  );
  const scopeTasks = detachedTasks.filter(
    (task) => taskScope(task) === activeId,
  );
  const imports = scopeImports.filter(
    (entry) =>
      (filter !== "active" || remoteShells[entry.id]?.phase === "connected") &&
      remoteProjectMatches(entry, query),
  );
  const pendingImports = scopeTasks.filter((task) =>
    remoteTaskMatches(task, query),
  );
  const hasRemoteContent = imports.length + pendingImports.length > 0;
  const tree = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const viewport = tree.current?.querySelector<HTMLElement>(
      "[data-slot=scroll-area-viewport]",
    );
    if (!viewport) return;
    viewport.scrollTop = scrollPositions.get(activeId) ?? 0;
    const remember = () => {
      scrollPositions.set(activeId, viewport.scrollTop);
    };
    viewport.addEventListener("scroll", remember, { passive: true });
    return () => viewport.removeEventListener("scroll", remember);
  }, [activeId, loaded]);

  const empty =
    active.nodes.length === 0 &&
    scopeImports.length === 0 &&
    scopeTasks.length === 0;
  const onSelectWorktree = useCallback(
    (path: string) => {
      useRemoteProjectState.getState().select(null);
      useBrowserStore.getState().setOpen(false);
      useRightPanelStore.getState().expandSection(null);
      useEditorStore.getState().show(path, null);
      selectWorktree(path);
      onNavigate?.();
    },
    [onNavigate, selectWorktree],
  );

  const onSelectRemote = useCallback(
    (id: string) => {
      useRemoteProjectState.getState().select(id);
      onNavigate?.();
    },
    [onNavigate],
  );

  function onSwitch(id: ScopeId) {
    if (id === activeId) return;
    useRemoteProjectState.getState().select(null);
    const previous = useWorkspaceStore.getState().selectedWorktreePath;
    setSearch({ id, text: "" });
    useProjectFilterStore.getState().setFilter("all");
    switchWorkspace(id);
    if (previous !== useWorkspaceStore.getState().selectedWorktreePath) {
      useBrowserStore.getState().setOpen(false);
      useRightPanelStore.getState().expandSection(null);
    }
  }

  return (
    <div className="flex h-full flex-col bg-sidebar text-sidebar-foreground">
      <div className="mx-2 mb-2.5 flex h-[46px] shrink-0 items-center justify-between border-b border-hairline pr-1 pl-1.5">
        {loaded ? (
          <WorkspaceSwitcher
            scopes={options}
            active={active}
            attention={attention}
            onSwitch={onSwitch}
          />
        ) : (
          <h2 className="text-ui font-semibold">{copy.sidebar.title}</h2>
        )}
        {loaded && (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <TooltipIconButton
                label={copy.workspaces.add}
                className="shrink-0"
              >
                <PlusIcon />
              </TooltipIconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="min-w-40">
              <DropdownMenuItem onSelect={() => askAddProject(true)}>
                {copy.sidebar.addProject}
              </DropdownMenuItem>
              {activeId !== null && (
                <DropdownMenuItem
                  onSelect={() =>
                    askFolderDialog({ mode: "create", parentId: activeId })
                  }
                >
                  {copy.folders.newFolder}
                </DropdownMenuItem>
              )}
            </DropdownMenuContent>
          </DropdownMenu>
        )}
      </div>
      {!empty && (
        <div className="flex flex-col items-start gap-2 px-2 pb-2">
          <SidebarSearch
            data-project-search
            value={query}
            aria-label={copy.sidebar.search}
            placeholder={copy.sidebar.searchPlaceholder}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") setQuery("");
            }}
          />
          <FilterStrip
            label={copy.sidebar.filterLabel}
            options={FILTER_OPTIONS}
            value={filter}
            onChange={(next) =>
              useProjectFilterStore.getState().setFilter(next)
            }
          />
        </div>
      )}

      <ScrollArea ref={tree} className="min-h-0 flex-1">
        {empty ? (
          <div className="px-3 pt-1">
            <p className="text-ui text-sidebar-foreground">
              {copy.sidebar.emptyTitle}
            </p>
            <p className="mt-1 text-meta text-muted-foreground">
              {copy.sidebar.emptyBody}
            </p>
          </div>
        ) : searched.nodes.length === 0 && !hasRemoteContent ? (
          <p className="px-3 text-ui text-muted-foreground">
            {query.trim() ? copy.sidebar.noMatches : copy.sidebar.activeEmpty}
          </p>
        ) : (
          <ul className="px-2 pb-2" onKeyDown={moveFocus}>
            <ProjectTree
              nodes={searched.nodes}
              context={{
                worktrees: searched.worktrees,
                pending,
                collapsedRepoIds,
                agents,
                selectedPath: selectedRemote ? null : selectedPath,
                onSelectWorktree,
                onSelectRemote,
                query,
                activeOnly: filter === "active",
                searching: query.trim().length > 0,
              }}
            />
            {hasRemoteContent && (
              <>
                <li className="mt-3 flex h-7 items-center px-1.5 text-meta font-medium tracking-wide text-muted-foreground uppercase">
                  {remoteCopy.remoteProjects}
                </li>
                {imports.map((entry) => (
                  <RemoteProjectRow
                    key={entry.id}
                    entry={entry}
                    onOpen={onSelectRemote}
                  />
                ))}
                {pendingImports.map((task) => (
                  <RemoteProjectTaskRow key={task.id} task={task} />
                ))}
              </>
            )}
          </ul>
        )}
      </ScrollArea>
    </div>
  );
}
