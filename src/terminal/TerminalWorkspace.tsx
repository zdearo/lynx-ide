import { lazy, Suspense, useEffect, useMemo, useState } from "react";
import { FolderSimpleIcon } from "@phosphor-icons/react";

import { Button } from "@/components/ui/button";
import { BotArea, BotTopBar } from "@/bots/BotMain";
import {
  selectedBotOf,
  selectedChannelOf,
  useBotsStore,
} from "@/bots/bots-store";
import { BrowserView } from "@/browser/BrowserView";
import { useBrowserStore } from "@/browser/browser-store";
import { changeSections } from "@/changes/change-sections";
import { useChangesStore } from "@/changes/changes-store";
import { useChangesViewStore } from "@/changes/changes-view-store";
import { ChangesPanel } from "@/changes/ChangesPanel";
import { useDialogStore } from "@/dialog-store";
import { FileTabs } from "@/editor/FileTabs";
import { isImagePath } from "@/editor/image-file";
import {
  activeFileOf,
  useEditorStore,
  type OpenFile,
} from "@/editor/editor-store";
import { cn } from "@/lib/utils";
import { useNavigationStore } from "@/navigation/navigation-store";
import { PullRequestPanel } from "@/pull-request/PullRequestPanel";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import {
  effectiveBotPanelTab,
  visibleBotPanelTabs,
} from "@/right-panel/bot-panel-tabs";
import { TeamNoteDialog } from "@/team/TeamNoteDialog";
import { useTeamStore } from "@/team/team-store";
import { TeamTopBar } from "@/team/TeamTopBar";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import "@/terminal/workspace-layout.css";

const WorkspaceContext = lazy(() =>
  import("@/right-panel/WorkspaceContext").then((m) => ({
    default: m.WorkspaceContext,
  })),
);
const ExpandedNotes = lazy(() =>
  import("@/right-panel/WorkspaceNotes").then((m) => ({
    default: m.ExpandedNotes,
  })),
);
const RightSidebar = lazy(() =>
  import("@/right-panel/RightSidebar").then((m) => ({
    default: m.RightSidebar,
  })),
);

// CodeMirror loads the first time a file opens, not at startup.
const FileEditor = lazy(() =>
  import("@/editor/FileEditor").then((m) => ({ default: m.FileEditor })),
);
// The team map is React Flow, loaded only when a worktree is switched to the team.
const TeamView = lazy(() =>
  import("@/team/TeamView").then((m) => ({ default: m.TeamView })),
);

export function TerminalWorkspace({
  onToggleSidebar,
  suspended = false,
}: {
  onToggleSidebar: () => void;
  suspended?: boolean;
}) {
  const loaded = useWorkspaceStore((state) => state.loaded);
  const repoCount = useWorkspaceStore((state) => state.repos.length);
  const path = useWorkspaceStore((state) => state.selectedWorktreePath);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const [visited, setVisited] = useState<string[]>([]);
  const openFile = useEditorStore((state) => activeFileOf(state, path));
  const browserOpen = useBrowserStore((state) => state.open) && !suspended;
  const contextOpen = useRightPanelStore((state) => state.dockedOpen);
  const rememberedRightTab = useRightPanelStore((state) => state.activeTab);
  const expanded = useRightPanelStore((state) => state.expandedSection);
  const creatingNote = useTeamStore((state) => state.creatingNote);
  const botsView = useNavigationStore((state) => state.activeView === "bots");
  const bot = useBotsStore(selectedBotOf);
  const channel = useBotsStore(selectedChannelOf);
  const activeBotPanelTab =
    effectiveBotPanelTab(
      visibleBotPanelTabs(bot !== null, channel !== null),
      rememberedRightTab,
    )?.id ?? null;

  // Remembers each worktree seen, so its team stays mounted. Set during render, as React allows for derived state.
  if (path && !visited.includes(path)) setVisited([...visited, path]);

  const paths = useMemo(() => {
    const live = new Set(
      Object.values(worktrees)
        .flat()
        .map((worktree) => worktree.path),
    );
    const mounted = visited.filter((item) => live.has(item));
    if (path && !mounted.includes(path)) mounted.push(path);
    return mounted;
  }, [worktrees, visited, path]);

  const editorVisible = Boolean(openFile && !browserOpen && !expanded);
  const mapVisible = !botsView && !browserOpen && !expanded && !editorVisible;

  const returnToTeam = () => {
    if (path) useEditorStore.getState().show(path, null);
    leaveWorkspaceSurface();
  };
  const leaveWorkspaceSurface = () => {
    useBrowserStore.getState().setOpen(false);
    useRightPanelStore.getState().expandSection(null);
  };

  return (
    <main className="relative flex min-w-0 flex-1 flex-col overflow-hidden bg-background">
      {botsView ? (
        <BotTopBar
          bot={bot}
          channel={channel}
          rightPanelOpen={contextOpen}
          activeRightPanelTab={activeBotPanelTab}
          onToggleSidebar={onToggleSidebar}
        />
      ) : (
        <TeamTopBar
          path={path}
          current={mapVisible}
          onReturn={returnToTeam}
          onToggleSidebar={onToggleSidebar}
        >
          {path && (
            <FileTabs
              worktreePath={path}
              onSelectFile={leaveWorkspaceSurface}
              editorActive={editorVisible}
            />
          )}
        </TeamTopBar>
      )}
      {creatingNote && path && !botsView && (
        <TeamNoteDialog key={path} worktree={path} />
      )}
      <div
        data-workspace-view={editorVisible && !botsView ? "editor" : undefined}
        className="relative min-h-0 flex-1 [--workspace-context-edge:17px] [--workspace-context-width:282px] max-[1120px]:[--workspace-context-width:246px] max-[1000px]:[--workspace-context-edge:10px] max-[1000px]:[--workspace-context-width:230px]"
      >
        {paths.map((teamPath) => {
          const shown = mapVisible && teamPath === path;
          return (
            <div
              key={teamPath}
              data-terminal-worktree={teamPath}
              inert={!shown}
              className={cn("absolute inset-0", !shown && "invisible")}
            >
              <Suspense fallback={null}>
                <TeamView worktree={teamPath} selected={shown} />
              </Suspense>
            </div>
          );
        })}
        {mapVisible && loaded && repoCount === 0 && <Welcome />}
        {botsView ? (
          // The bot panel floats over the workspace, so the chat gives it room, as the editor does: its composer stays clear.
          <div
            className={cn(
              "absolute inset-0 transition-[right] duration-200 ease-out motion-reduce:transition-none",
              contextOpen && "right-[min(18rem,calc(100%-3rem))]",
            )}
          >
            <BotArea />
          </div>
        ) : browserOpen ? (
          <BrowserView onReturn={returnToTeam} />
        ) : expanded === "pull-request" ? (
          <PullRequestPanel embedded full />
        ) : expanded === "notes" && path ? (
          <Suspense fallback={null}>
            <ExpandedNotes worktree={path} />
          </Suspense>
        ) : expanded === "changes" ? (
          <ExpandedChanges path={path} openFile={openFile} />
        ) : editorVisible && path && openFile ? (
          <div
            data-workspace-file-editor
            className={cn(
              "absolute inset-0 transition-[right] duration-200 ease-out motion-reduce:transition-none",
              contextOpen &&
                "right-[min(calc(var(--workspace-context-width)+var(--workspace-context-edge)+2.75rem),calc(100%-5rem))]",
            )}
          >
            <Suspense fallback={null}>
              <FileEditor worktreePath={path} file={openFile} />
            </Suspense>
          </div>
        ) : null}
        <Suspense fallback={null}>
          {botsView
            ? contextOpen && (
                <aside
                  id="side-panel"
                  aria-label={copy.rightPanel.label}
                  className="absolute inset-y-0 right-0 z-20 w-[min(18rem,100%)] border-l border-hairline"
                >
                  <RightSidebar />
                </aside>
              )
            : !browserOpen && !expanded && <WorkspaceContext />}
        </Suspense>
      </div>
    </main>
  );
}

function ExpandedChanges({
  path,
  openFile,
}: {
  path: string | null;
  openFile: OpenFile | null;
}) {
  const view = useChangesViewStore((state) => state.view);
  const changes = useChangesStore((state) =>
    path ? state.byWorktree[path] : undefined,
  );
  const first = useMemo(
    () => changeSections(changes?.files ?? [])[0]?.entries[0]?.file,
    [changes?.files],
  );
  const currentChange =
    openFile && !openFile.commit
      ? changes?.files.find((file) => file.path === openFile.path)
      : undefined;
  const shownFile =
    openFile &&
    (view === "commits"
      ? openFile.commit !== null
      : currentChange &&
        (openFile.view === "diff" || isImagePath(openFile.path)))
      ? openFile
      : undefined;
  const initialChange = currentChange ?? first;

  useEffect(() => {
    if (view !== "changes" || shownFile || !path || !initialChange) return;
    void useEditorStore.getState().open(path, initialChange.path, {
      preview: true,
      view: "diff",
      originalPath: initialChange.originalPath,
    });
  }, [view, path, initialChange, shownFile]);

  return (
    <div className="@container h-full min-h-0">
      <div className="grid h-full min-h-0 grid-rows-[min(42%,17.5rem)_minmax(0,1fr)] @min-[36rem]:grid-cols-[min(14.625rem,32%)_minmax(0,1fr)] @min-[36rem]:grid-rows-1">
        <aside className="min-h-0 border-b border-hairline bg-sidebar @min-[36rem]:border-r @min-[36rem]:border-b-0">
          <ChangesPanel embedded />
        </aside>
        {path && shownFile ? (
          <Suspense fallback={null}>
            <FileEditor worktreePath={path} file={shownFile} />
          </Suspense>
        ) : (
          <p className="px-4 pt-3 text-ui text-muted-foreground">
            {view === "commits"
              ? copy.rightPanel.chooseCommitFile
              : changes?.status === "ready" && !first
                ? copy.changes.clean
                : null}
          </p>
        )}
      </div>
    </div>
  );
}

function Welcome() {
  const askAddProject = useDialogStore((state) => state.askAddProject);

  return (
    <div className="absolute inset-0 flex flex-col items-center justify-center gap-4 px-6 text-center">
      <div className="max-w-sm">
        <h2 className="text-sm font-medium">{copy.welcome.title}</h2>
        <p className="mt-1 text-ui text-muted-foreground">
          {copy.welcome.body}
        </p>
      </div>
      <Button onClick={() => askAddProject(true)}>
        <FolderSimpleIcon />
        {copy.sidebar.addProject}
      </Button>
    </div>
  );
}
