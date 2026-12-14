import {
  useCallback,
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
import { RemoteProjectTaskRow } from "@/remote/RemoteProjectRows";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { remoteTaskMatches } from "@/remote/remote-project-state";
import { copy } from "@/ui-copy";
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
import {
  filterScopeForWindow,
  filterWorktreesForWindow,
  ownerOfRepo,
  ownerOfWorktree,
  windowContentFilter,
} from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";
import { MAIN_WINDOW_LABEL } from "@/windows/window-identity";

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
  const loaded = useWorkspaceStore((state) => state.loaded);
  const activeId = useWorkspaceStore((state) => state.activeWorkspaceId);
  const switchWorkspace = useWorkspaceStore((state) => state.switchWorkspace);
  const askFolderDialog = useDialogStore((state) => state.askFolderDialog);
  const windowLabel = useWindowStore((state) => state.label);
  const windows = useWindowStore((state) => state.windows);
  const index = useMemo(() => projectScopes(folders, repos), [folders, repos]);
  const windowFilter = useMemo(
    () => windowContentFilter(windows, windowLabel),
    [windows, windowLabel],
  );
  const visibleScopes = useMemo(() => {
    if (windowFilter.workspaces === null) return index.scopes;
    return index.scopes.flatMap((scope) => {
      const filtered = filterScopeForWindow(scope, worktrees, windowFilter);
      return filtered ? [filtered] : [];
    });
  }, [index, worktrees, windowFilter]);
  const tasks = useRemoteProjectState((state) => state.tasks);
  const active =
    visibleScopes.find((scope) => (scope.workspace?.id ?? null) === activeId) ??
    visibleScopes[0];
  const visibleWorktrees = useMemo(
    () =>
      active && windowFilter.worktrees !== null
        ? filterWorktreesForWindow(active, worktrees, windowFilter)
        : worktrees,
    [active, worktrees, windowFilter],
  );
  const attention = useMemo(() => {
    const result = new Set<ScopeId>();
    for (const [repoId, id] of index.byRepo) {
      if (
        visibleWorktrees[repoId]?.some(
          ({ path }) => agents.get(path)?.needingYou,
        )
      )
        result.add(id);
    }
    return result;
  }, [index, visibleWorktrees, agents]);
  const options =
    active && visibleScopes.includes(active)
      ? visibleScopes
      : active
        ? [...visibleScopes, active]
        : visibleScopes;
  const filter = useProjectFilterStore((state) => state.filter);
  const shown = useMemo(
    () =>
      !active
        ? []
        : filter === "active"
          ? onlyActive(
              active.nodes,
              activeRepoIds(active.repos, visibleWorktrees, sessions),
            )
          : active.nodes,
    [active, visibleWorktrees, sessions, filter],
  );
  const [search, setSearch] = useState<{ id: ScopeId; text: string }>({
    id: activeId,
    text: "",
  });
  const query = search.id === activeId ? search.text : "";
  const setQuery = (text: string) => setSearch({ id: activeId, text });
  const searched = useMemo(
    () => searchProjects(shown, visibleWorktrees, query),
    [shown, visibleWorktrees, query],
  );
  const windowOwners = useMemo(() => {
    if (windowFilter.workspaces !== null) return undefined;
    if (
      !windows.some(
        (window) => window.label !== windowLabel && window.claims.length > 0,
      )
    )
      return undefined;
    const context = { repos, folders, worktrees };
    const repoOwners: Record<string, string> = {};
    for (const repo of repos) {
      const owner = ownerOfRepo(windows, context, repo.id);
      if (owner !== MAIN_WINDOW_LABEL) repoOwners[repo.id] = owner;
    }
    const worktreeOwners: Record<string, string> = {};
    for (const repo of repos)
      for (const entry of worktrees[repo.id] ?? []) {
        const owner = ownerOfWorktree(windows, context, entry.path);
        if (owner !== MAIN_WINDOW_LABEL) worktreeOwners[entry.path] = owner;
      }
    if (
      Object.keys(repoOwners).length === 0 &&
      Object.keys(worktreeOwners).length === 0
    )
      return undefined;
    return { repos: repoOwners, worktrees: worktreeOwners };
  }, [windowFilter, windows, windowLabel, repos, folders, worktrees]);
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

  const ownTasks = tasks.filter(
    ({ request }) =>
      request.kind !== "worktree" && request.scopeId === activeId,
  );
  const visibleTasks = ownTasks.filter((task) =>
    remoteTaskMatches(task, query),
  );
  const empty = !active || (active.nodes.length === 0 && ownTasks.length === 0);
  const onSelectWorktree = useCallback(
    (path: string) => {
      const owner = ownerOfWorktree(
        useWindowStore.getState().windows,
        {
          repos: useWorkspaceStore.getState().repos,
          folders: useWorkspaceStore.getState().folders,
          worktrees: useWorkspaceStore.getState().worktrees,
        },
        path,
      );
      if (owner !== useWindowStore.getState().label) {
        void useWindowStore
          .getState()
          .focus(owner)
          .catch(() => undefined);
        return;
      }
      useBrowserStore.getState().setOpen(false);
      useRightPanelStore.getState().expandSection(null);
      useEditorStore.getState().show(path, null);
      selectWorktree(path);
      onNavigate?.();
    },
    [onNavigate, selectWorktree],
  );

  function onSwitch(id: ScopeId) {
    if (id === activeId) return;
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
        {loaded && active ? (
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
        ) : searched.nodes.length === 0 && visibleTasks.length === 0 ? (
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
                selectedPath,
                onSelectWorktree,
                searching: query.trim().length > 0,
                windowOwners,
              }}
            />
            {visibleTasks.map((task) => (
              <RemoteProjectTaskRow key={task.id} task={task} />
            ))}
          </ul>
        )}
      </ScrollArea>
    </div>
  );
}
