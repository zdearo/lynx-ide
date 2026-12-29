import {
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { PlusIcon } from "@/components/icons/line-icons";

import { PulseIcon } from "@phosphor-icons/react";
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
import type { ScopeId } from "@/workspace/projects/project-scopes";
import { useWorkspaceScopes } from "@/workspace/projects/use-workspace-scopes";
import {
  activeRepoIds,
  onlyActive,
  searchProjects,
} from "@/workspace/projects/project-filter";
import { useProjectFilterStore } from "@/workspace/projects/project-filter-store";
import { ProjectTree } from "@/workspace/projects/ProjectTree";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { ownerOfRepo, ownerOfWorktree } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";
import { MAIN_WINDOW_LABEL } from "@/windows/window-identity";

const scrollPositions = new Map<ScopeId, number>();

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
  const loaded = useWorkspaceStore((state) => state.loaded);
  const activeId = useWorkspaceStore((state) => state.activeWorkspaceId);
  const windowLabel = useWindowStore((state) => state.label);
  const windows = useWindowStore((state) => state.windows);
  const { active, visibleWorktrees, windowFilter, agents } =
    useWorkspaceScopes();
  const tasks = useRemoteProjectState((state) => state.tasks);
  const sessions = useTerminalStore((state) => state.sessions);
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
  if (search.id !== activeId) setSearch({ id: activeId, text: "" });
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

  return (
    <div className="flex h-full flex-col bg-sidebar text-sidebar-foreground">
      <h2 className="sr-only">{copy.sidebar.title}</h2>
      <div className="flex items-center gap-1 p-2">
        <div className="min-w-0 flex-1">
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
        </div>
        <TooltipIconButton
          size="icon"
          label={copy.sidebar.activeOnly}
          aria-pressed={filter === "active"}
          className="shrink-0 aria-pressed:bg-muted aria-pressed:text-live"
          onClick={() =>
            useProjectFilterStore
              .getState()
              .setFilter(filter === "active" ? "all" : "active")
          }
        >
          <PulseIcon />
        </TooltipIconButton>
        {loaded && (
          <TooltipIconButton
            size="icon"
            label={copy.sidebar.addProject}
            className="shrink-0"
            onClick={() => askAddProject(true)}
          >
            <PlusIcon />
          </TooltipIconButton>
        )}
      </div>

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
