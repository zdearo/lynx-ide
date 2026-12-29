import { BrowserSection } from "@/browser/BrowserSection";
import { closeWide } from "@/right-panel/close-wide";
import { XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { EmulatorAddDialog } from "@/emulator/EmulatorAddDialog";
import { EmulatorSection } from "@/emulator/EmulatorSection";
import { RIGHT_PANEL_TABS } from "@/right-panel/right-panel-tabs";
import { InboxDetail } from "@/inbox/InboxDetail";
import { useChatStore } from "@/chat/chat-store";
import { useInboxStore } from "@/inbox/inbox-store";
import { useTerminalStore } from "@/terminal/terminal-store";
import { lazy, Suspense, useEffect, useMemo, useState } from "react";
import { FolderSimpleIcon } from "@phosphor-icons/react";

import { Button } from "@/components/ui/button";
import { BotWorkspace } from "@/bots/BotMain";
import { useHomeBotsStore } from "@/bots/home-bots-store";
import { useConfigStore } from "@/config/config-store";
import { PanelControls } from "@/right-panel/PanelControls";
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
// CodeMirror loads the first time a file opens, not at startup.
const NewConversation = lazy(() =>
  import("@/chat/ChatView").then((m) => ({ default: m.NewConversation })),
);
const ChatView = lazy(() =>
  import("@/chat/ChatView").then((m) => ({ default: m.ChatView })),
);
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
  const expanded = useRightPanelStore((state) => state.expandedSection);
  const creatingNote = useTeamStore((state) => state.creatingNote);
  // A bot pinned in Home takes the centre without leaving Home.
  const homeBot = useHomeBotsStore((state) => state.open);
  const botsView = useNavigationStore(
    (state) =>
      state.activeView === "bots" ||
      (homeBot && state.activeView === "projects"),
  );
  const inboxView = useNavigationStore((state) => state.activeView === "inbox");
  const inboxSelected = useInboxStore((state) => state.selected);
  const decision = inboxView && !suspended ? inboxSelected : null;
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

  const chatLayout = useConfigStore(
    (state) => state.snapshot?.config.layout.mode === "chat",
  );
  // A terminal session picked in the chat layout is shown focused on the map, which holds it.
  const picked = useChatStore((state) =>
    path ? state.terminal[path] : undefined,
  );
  const shownTerminal = useTerminalStore((state) =>
    chatLayout && state.sessions.some((session) => session.id === picked)
      ? picked
      : undefined,
  );
  const member = useTeamStore(
    (state) =>
      state.members.find(
        (entry) => entry.kind === "agent" && entry.sessionId === shownTerminal,
      )?.id,
  );
  useEffect(() => {
    if (!shownTerminal || !member) return;
    useTeamStore.getState().showSession(shownTerminal);
    useTeamStore.getState().focusTerminal(member);
  }, [shownTerminal, member]);
  const chatVisible = chatLayout && !shownTerminal;
  const editorVisible = Boolean(openFile && !expanded);
  // Whatever needs room takes half of the workspace; the conversation or map keeps the other.
  const wide = !botsView && !decision && Boolean(expanded || editorVisible);
  const mapVisible = !botsView;
  const wideTitle = expanded
    ? RIGHT_PANEL_TABS.find((tab) => tab.id === expanded)?.label
    : openFile?.path.split("/").pop();

  const returnToTeam = () => {
    if (path) useEditorStore.getState().show(path, null);
    leaveWorkspaceSurface();
  };
  const leaveWorkspaceSurface = () => {
    useRightPanelStore.getState().expandSection(null);
  };

  return (
    <main
      data-workspace-frame
      className={cn(
        "relative flex min-w-0 flex-1 gap-1.5 [--workspace-context-width:282px] max-[1120px]:[--workspace-context-width:246px] max-[1000px]:[--workspace-context-width:230px]",
        suspended && "hidden",
      )}
    >
      <div className="surface-block relative flex min-h-0 min-w-0 flex-1 flex-col bg-background">
        {botsView ? (
          <BotWorkspace onToggleSidebar={onToggleSidebar} />
        ) : suspended || decision ? null : (
          <TeamTopBar
            path={path}
            current={mapVisible && !wide}
            onReturn={returnToTeam}
            onToggleSidebar={onToggleSidebar}
            actions={
              <>
                {chatLayout && mapVisible && path && (
                  <NewConversation worktree={path} />
                )}
                <PanelControls />
              </>
            }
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
        {decision && <InboxDetail selected={decision} />}
        {creatingNote && path && !botsView && (
          <TeamNoteDialog key={path} worktree={path} />
        )}
        <div
          data-workspace-view={
            botsView ? undefined : editorVisible ? "editor" : "map"
          }
          // Park the Team canvas behind Bots without taking part in its layout.
          // Keep measurable PTYs instead of display:none (which measures 0x0).
          // Inert keeps the parked canvas out of tab order and a11y.
          inert={botsView || decision !== null}
          className={cn(
            "min-h-0",
            botsView ? "invisible absolute inset-0" : "flex flex-1",
          )}
        >
          <div
            data-workspace-center
            className="relative min-h-0 min-w-0 flex-1"
          >
            {paths.map((teamPath) => {
              // The chat layout keeps the map mounted underneath: switching ends nothing.
              const shown =
                !suspended && mapVisible && !chatVisible && teamPath === path;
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
            {chatVisible && mapVisible && path && (
              <div className={cn("absolute inset-0")}>
                <Suspense fallback={null}>
                  <ChatView worktree={path} />
                </Suspense>
              </div>
            )}
          </div>
        </div>
      </div>
      {wide && (
        <section
          aria-label={wideTitle}
          className="surface-block relative flex min-h-0 min-w-0 flex-1 flex-col bg-background max-[900px]:absolute max-[900px]:inset-0 max-[900px]:z-30"
        >
          <header className="flex h-9 shrink-0 items-center gap-2 pr-1 pl-3">
            <h2 className="min-w-0 flex-1 truncate text-ui">{wideTitle}</h2>
            <TooltipIconButton
              label={copy.rightPanel.hide(wideTitle ?? "")}
              onClick={() => closeWide(path)}
            >
              <XIcon />
            </TooltipIconButton>
          </header>
          <div className="relative min-h-0 flex-1">
            <Suspense fallback={null}>
              {expanded === "pull-request" ? (
                <PullRequestPanel embedded full />
              ) : expanded === "notes" && path ? (
                <ExpandedNotes worktree={path} />
              ) : expanded === "changes" ? (
                <ExpandedChanges path={path} openFile={openFile} />
              ) : expanded === "browser" ? (
                <BrowserSection expanded />
              ) : expanded === "emulator" ? (
                <EmulatorSection expanded />
              ) : path && openFile ? (
                <div data-workspace-file-editor className="absolute inset-0">
                  <FileEditor worktreePath={path} file={openFile} />
                </div>
              ) : null}
            </Suspense>
          </div>
        </section>
      )}
      <EmulatorAddDialog />
      <Suspense fallback={null}>
        {!botsView && !expanded && <WorkspaceContext />}
      </Suspense>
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
      <div className="grid h-full min-h-0 grid-rows-[min(42%,17.5rem)_minmax(0,1fr)] @min-[30rem]:grid-cols-[min(14.625rem,40%)_minmax(0,1fr)] @min-[30rem]:grid-rows-1">
        <aside className="min-h-0 border-b border-hairline bg-sidebar @min-[30rem]:border-r @min-[30rem]:border-b-0">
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
