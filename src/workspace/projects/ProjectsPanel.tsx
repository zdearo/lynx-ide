import {
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  type KeyboardEvent,
} from "react";
import { CaretRightIcon, PlusIcon } from "@/components/icons/line-icons";
import { waiting } from "@/inbox/inbox-items";
import { useInboxItems } from "@/inbox/use-inbox-items";
import { PinnedBots } from "@/bots/PinnedBots";
import { useHomeBotsStore } from "@/bots/home-bots-store";
import { useNavigationStore } from "@/navigation/navigation-store";

import { TrayIcon } from "@phosphor-icons/react";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { ScrollArea } from "@/components/ui/scroll-area";
import { useDialogStore } from "@/dialog-store";
import { useBrowserStore } from "@/browser/browser-store";
import { useEditorStore } from "@/editor/editor-store";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { useTerminalStore } from "@/terminal/terminal-store";
import { RemoteProjectTaskRow } from "@/remote/RemoteProjectRows";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { copy } from "@/ui-copy";
import type { ScopeId } from "@/workspace/projects/project-scopes";
import { useWorkspaceScopes } from "@/workspace/projects/use-workspace-scopes";
import {
  activeRepoIds,
  onlyActive,
  sortRepos,
} from "@/workspace/projects/project-filter";
import { useChatStore } from "@/chat/chat-store";
import { useConfigStore } from "@/config/config-store";
import { FlatSessions } from "@/workspace/projects/FlatSessions";
import {
  NewSessionAction,
  SearchSessionsAction,
} from "@/workspace/projects/HomeActions";
import {
  byOrder,
  useSidebarViewStore,
} from "@/workspace/projects/sidebar-view-store";
import { SidebarViewMenu } from "@/workspace/projects/SidebarViewMenu";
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

/** The way into the inbox, set apart above the projects. */
function InboxEntry() {
  const count = waiting(useInboxItems()).length;
  return (
    <div className="px-2">
      <button
        type="button"
        onClick={() => useNavigationStore.getState().selectView("inbox", true)}
        className="flex h-7 w-full items-center gap-2 rounded-md px-1.5 text-left text-ui outline-none hover:bg-sidebar-accent/50 focus-visible:ring-2 focus-visible:ring-ring"
      >
        <TrayIcon aria-hidden className="size-4 shrink-0" />
        <span className="min-w-0 flex-1 truncate">{copy.inbox.title}</span>
        {count > 0 && (
          <span className="text-meta text-attention tabular-nums">
            {count}
            <span className="sr-only">, {copy.inbox.count(count)}</span>
          </span>
        )}
        <CaretRightIcon
          aria-hidden
          className="size-3.5 shrink-0 text-muted-foreground"
        />
      </button>
    </div>
  );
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
  const chats = useChatStore((state) => state.chats);
  const transcripts = useChatStore((state) => state.transcripts);
  const filter = useProjectFilterStore((state) => state.filter);
  const shown = useMemo(
    () =>
      !active
        ? []
        : filter === "active"
          ? onlyActive(
              active.nodes,
              activeRepoIds(
                active.repos,
                visibleWorktrees,
                sessions,
                // A conversation at work counts as much as a running terminal.
                chats
                  .filter(
                    (chat) =>
                      transcripts[chat.id]?.busy ||
                      transcripts[chat.id]?.items.some(
                        (item) => item.kind === "permission",
                      ),
                  )
                  .map((chat) => chat.worktree),
              ),
            )
          : active.nodes,
    [active, visibleWorktrees, sessions, filter, chats, transcripts],
  );
  const bySession = useConfigStore(
    (state) => state.snapshot?.config.layout.mode === "chat",
  );
  const group = useSidebarViewStore((state) => state.group);
  const sort = useSidebarViewStore((state) => state.sort);
  const projectOrder = useSidebarViewStore((state) => state.order.projects);
  const flat = bySession && group !== "project";
  const sorted = useMemo(
    () =>
      sortRepos(shown, (ids) => {
        if (sort === "manual") return byOrder(ids, projectOrder, (id) => id);
        const latest = (id: string) => {
          const paths = new Set(
            (visibleWorktrees[id] ?? []).map((worktree) => worktree.path),
          );
          return Math.max(
            0,
            ...chats
              .filter((c) => paths.has(c.worktree))
              .map((c) => c.startedAt),
            ...sessions
              .filter((s) => paths.has(s.worktreePath))
              .map((s) => s.startedAt),
          );
        };
        return [...ids].sort((a, b) => latest(b) - latest(a));
      }),
    [shown, sort, projectOrder, visibleWorktrees, chats, sessions],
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
      useHomeBotsStore.getState().leave();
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
      {bySession && (
        <div className="px-2 pt-2">
          <NewSessionAction onNavigate={onNavigate} />
        </div>
      )}
      <InboxEntry />
      {bySession && (
        <div className="px-2">
          <SearchSessionsAction onNavigate={onNavigate} />
        </div>
      )}
      <PinnedBots onNavigate={onNavigate} />
      <div className="flex h-9 shrink-0 items-center gap-0.5 pr-2 pl-3.5">
        <h3 className="flex-1 text-meta text-muted-foreground">
          {flat ? copy.sessions.heading : copy.sidebar.title}
        </h3>
        <SidebarViewMenu sessions={bySession} />
        {loaded && (
          <TooltipIconButton
            size="icon-xs"
            label={copy.sidebar.addProject}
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
        ) : flat ? (
          <ul className="px-2 pb-2" onKeyDown={moveFocus}>
            <FlatSessions
              repos={active.repos}
              worktrees={visibleWorktrees}
              byStatus={group === "status"}
            />
          </ul>
        ) : sorted.length === 0 && ownTasks.length === 0 ? (
          <p className="px-3 text-ui text-muted-foreground">
            {copy.sidebar.activeEmpty}
          </p>
        ) : (
          <ul className="px-2 pb-2" onKeyDown={moveFocus}>
            <ProjectTree
              nodes={sorted}
              context={{
                worktrees: visibleWorktrees,
                pending,
                collapsedRepoIds,
                agents,
                selectedPath,
                onSelectWorktree,
                windowOwners,
              }}
            />
            {ownTasks.map((task) => (
              <RemoteProjectTaskRow key={task.id} task={task} />
            ))}
          </ul>
        )}
      </ScrollArea>
    </div>
  );
}
