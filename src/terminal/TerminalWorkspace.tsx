import { lazy, Suspense, useMemo, useState } from "react";
import { ArrowLeftIcon, FolderSimpleIcon } from "@phosphor-icons/react";

import { Button } from "@/components/ui/button";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { BotArea, BotTopBar } from "@/bots/BotMain";
import {
  selectedBotOf,
  selectedChannelOf,
  useBotsStore,
} from "@/bots/bots-store";
import { BrowserView } from "@/browser/BrowserView";
import { useBrowserStore } from "@/browser/browser-store";
import { ChangesPanel } from "@/changes/ChangesPanel";
import { useDialogStore } from "@/dialog-store";
import { FileTabs } from "@/editor/FileTabs";
import { activeFileOf, useEditorStore } from "@/editor/editor-store";
import { cn } from "@/lib/utils";
import { useNavigationStore } from "@/navigation/navigation-store";
import { PullRequestPanel } from "@/pull-request/PullRequestPanel";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { TeamTopBar } from "@/team/TeamTopBar";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

const WorkspaceContext = lazy(() =>
  import("@/right-panel/WorkspaceContext").then((m) => ({
    default: m.WorkspaceContext,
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
}: {
  onToggleSidebar: () => void;
}) {
  const loaded = useWorkspaceStore((state) => state.loaded);
  const repoCount = useWorkspaceStore((state) => state.repos.length);
  const path = useWorkspaceStore((state) => state.selectedWorktreePath);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const [visited, setVisited] = useState<string[]>([]);
  const openFile = useEditorStore((state) => activeFileOf(state, path));
  const browserOpen = useBrowserStore((state) => state.open);
  const contextOpen = useRightPanelStore((state) => state.dockedOpen);
  const expanded = useRightPanelStore((state) => state.expandedSection);
  const botsView = useNavigationStore((state) => state.activeView === "bots");
  const bot = useBotsStore(selectedBotOf);
  const channel = useBotsStore(selectedChannelOf);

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
    useBrowserStore.getState().setOpen(false);
    useRightPanelStore.getState().expandSection(null);
  };
  const toggleContext = () => useRightPanelStore.getState().toggle(true);

  return (
    <main className="relative flex min-w-0 flex-1 flex-col overflow-hidden bg-background">
      {botsView ? (
        <BotTopBar
          bot={bot}
          channel={channel}
          rightPanelOpen={contextOpen}
          onToggleSidebar={onToggleSidebar}
          onToggleRightPanel={toggleContext}
        />
      ) : (
        !browserOpen && (
          <TeamTopBar
            path={path}
            onToggleSidebar={onToggleSidebar}
            showTeamActions={mapVisible}
          >
            {!mapVisible && (
              <TooltipIconButton
                label={copy.team.switchToTeam}
                onClick={returnToTeam}
              >
                <ArrowLeftIcon weight="regular" />
              </TooltipIconButton>
            )}
            {path && !expanded && <FileTabs worktreePath={path} />}
          </TeamTopBar>
        )
      )}
      <div className="relative min-h-0 flex-1">
        {paths.map((teamPath) => {
          const shown = mapVisible && teamPath === path;
          return (
            <div
              key={teamPath}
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
        ) : expanded === "changes" ? (
          <div className="grid h-full min-h-0 grid-cols-[min(16rem,40%)_minmax(0,1fr)]">
            <aside className="min-h-0 border-r border-hairline bg-sidebar">
              <ChangesPanel embedded />
            </aside>
            {path && openFile && (
              <Suspense fallback={null}>
                <FileEditor worktreePath={path} file={openFile} />
              </Suspense>
            )}
          </div>
        ) : editorVisible && path && openFile ? (
          <div
            className={cn(
              "absolute inset-0 transition-[right] duration-200 ease-out motion-reduce:transition-none",
              contextOpen && "right-[min(18rem,calc(100%-3rem))]",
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
                <aside className="absolute inset-y-0 right-0 z-20 w-[min(18rem,100%)] border-l border-hairline">
                  <RightSidebar />
                </aside>
              )
            : !browserOpen && <WorkspaceContext />}
        </Suspense>
      </div>
    </main>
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
