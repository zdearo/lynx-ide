import { lazy, Suspense } from "react";
import { FolderSimpleIcon } from "@phosphor-icons/react";

import { BotWorkspace } from "@/bots/BotMain";
import { useHomeBotsStore } from "@/bots/home-bots-store";
import { Button } from "@/components/ui/button";
import { useDialogStore } from "@/dialog-store";
import { EmulatorAddDialog } from "@/emulator/EmulatorAddDialog";
import { InboxDetail } from "@/inbox/InboxDetail";
import { useInboxStore } from "@/inbox/inbox-store";
import { cn } from "@/lib/utils";
import { useNavigationStore } from "@/navigation/navigation-store";
import { TeamNoteDialog } from "@/team/TeamNoteDialog";
import { useTeamStore } from "@/team/team-store";
import { WorkspaceTopBar } from "@/navigation/WorkspaceTopBar";
import { copy } from "@/ui-copy";
import { PanelControls } from "@/work-area/PanelControls";
import { WorkArea } from "@/work-area/WorkArea";
import { useWorkAreaStore } from "@/work-area/work-area-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import "@/terminal/workspace-layout.css";

const NewConversation = lazy(() =>
  import("@/chat/ChatView").then((m) => ({ default: m.NewConversation })),
);
const ChatView = lazy(() =>
  import("@/chat/ChatView").then((m) => ({ default: m.ChatView })),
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
  const open = useWorkAreaStore((state) => state.open);
  const chatWidth = useWorkAreaStore((state) => state.chatWidth);
  const creatingNote = useTeamStore((state) => state.creatingNote);
  const beside = open && !botsView && !decision && path !== null;

  return (
    <main
      data-workspace-frame
      className={cn(
        "@container relative flex min-w-0 flex-1 gap-1.5",
        suspended && "hidden",
      )}
    >
      <div
        data-workspace-center
        style={{ "--chat-width": `${chatWidth}px` } as React.CSSProperties}
        className={cn(
          "surface-block relative flex min-h-0 min-w-0 flex-col bg-background",
          // The conversation keeps its width; what grows or shrinks is the work area beside it.
          beside
            ? "w-[clamp(450px,var(--chat-width),max(450px,100%-486px))] shrink-0 @max-[936px]:w-full @max-[936px]:shrink"
            : "flex-1",
        )}
      >
        {botsView ? (
          <BotWorkspace onToggleSidebar={onToggleSidebar} />
        ) : suspended || decision ? null : (
          <WorkspaceTopBar
            path={path}
            onToggleSidebar={onToggleSidebar}
            actions={
              <>
                {path && <NewConversation worktree={path} />}
                <PanelControls />
              </>
            }
          />
        )}
        {decision && <InboxDetail selected={decision} />}
        {!botsView && !decision && (
          <div className="relative min-h-0 flex-1">
            {loaded && repoCount === 0 && <Welcome />}
            {path && (
              <div className="absolute inset-0">
                <Suspense fallback={null}>
                  <ChatView worktree={path} />
                </Suspense>
              </div>
            )}
          </div>
        )}
      </div>
      {beside && !suspended && <WorkArea worktree={path} />}
      {creatingNote && path && <TeamNoteDialog key={path} worktree={path} />}
      <EmulatorAddDialog />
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
