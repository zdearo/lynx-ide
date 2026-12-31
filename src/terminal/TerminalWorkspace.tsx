import { lazy, Suspense, useEffect, useState } from "react";
import { FolderSimpleIcon } from "@phosphor-icons/react";

import { BotWorkspace } from "@/bots/BotMain";
import {
  selectedBotOf,
  selectedChannelOf,
  useBotsStore,
} from "@/bots/bots-store";
import { botOnScreen, useHomeBotsStore } from "@/bots/home-bots-store";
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
import { WorkHeader } from "@/work-area/WorkHeader";
import { ContextMeter } from "@/chat/ContextMeter";
import { centerClass, WorkArea } from "@/work-area/WorkArea";
import { useWorkAreaStore } from "@/work-area/work-area-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import "@/terminal/workspace-layout.css";

const ChatView = lazy(() =>
  import("@/chat/ChatView").then((m) => ({ default: m.ChatView })),
);

export function TerminalWorkspace({
  onToggleSidebar,
  suspended = false,
  context,
}: {
  onToggleSidebar: () => void;
  suspended?: boolean;
  context?: React.ReactNode;
}) {
  const loaded = useWorkspaceStore((state) => state.loaded);
  const repoCount = useWorkspaceStore((state) => state.repos.length);
  const path = useWorkspaceStore((state) => state.selectedWorktreePath);
  // A bot or a channel takes the centre: always in Bots, in Home once one is picked there.
  const homeBot = useHomeBotsStore((state) => state.open);
  const hasBot = useBotsStore(
    (state) => !!(selectedBotOf(state) ?? selectedChannelOf(state)),
  );
  const activeView = useNavigationStore((state) => state.activeView);
  const inboxView = useNavigationStore((state) => state.activeView === "inbox");
  const inboxSelected = useInboxStore((state) => state.selected);
  const decision = inboxView && !suspended ? inboxSelected : null;
  // The inbox lists beside whatever Home had in the centre.
  const botsView =
    !decision && botOnScreen(inboxView ? "projects" : activeView, homeBot);
  const open = useWorkAreaStore((state) => state.open);
  const chatWidth = useWorkAreaStore((state) => state.chatWidth);
  const creatingNote = useTeamStore((state) => state.creatingNote);
  const fits = !botsView && !decision && path !== null;
  const areaFits = fits || (botsView && hasBot);
  const beside = open && areaFits;
  // Only the toggle animates; dragging, resizing and changing view follow at once.
  const [toggle, setToggle] = useState({ open, moving: false });
  if (toggle.open !== open) setToggle({ open, moving: true });
  useEffect(() => {
    if (!toggle.moving) return;
    const timer = setTimeout(() => setToggle({ open, moving: false }), 234);
    return () => clearTimeout(timer);
  }, [toggle, open]);

  return (
    <main
      data-workspace-frame
      style={{ "--chat-width": `${chatWidth}px` } as React.CSSProperties}
      className={cn(
        "@container relative flex min-w-0 flex-1 gap-1.5",
        suspended && "hidden",
      )}
    >
      {botsView ? (
        <BotWorkspace
          onToggleSidebar={onToggleSidebar}
          frame={{
            center: centerClass(beside, toggle.moving),
            area: areaFits && (open || toggle.moving) && !suspended,
            closing: !open,
          }}
        />
      ) : (
        <div
          data-workspace-center
          // The conversation keeps its width; what grows or shrinks is the work area beside it.
          className={centerClass(beside, toggle.moving)}
        >
          {suspended || decision ? null : (
            <WorkspaceTopBar
              path={path}
              context={context}
              onToggleSidebar={onToggleSidebar}
              actions={
                path && (
                  <>
                    <ContextMeter worktree={path} />
                    <WorkHeader worktree={path} />
                  </>
                )
              }
            />
          )}
          {decision && <InboxDetail selected={decision} />}
          {!decision && (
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
      )}
      {fits && (open || toggle.moving) && !suspended && (
        <WorkArea worktree={path} closing={!open} />
      )}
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
