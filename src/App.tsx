import { lazy, Suspense, useCallback, useEffect } from "react";
import { toast } from "sonner";

import { commands, events } from "@/bindings";
import { useBrowserStore } from "@/browser/browser-store";
import { useAgentCatalogStore } from "@/agents/agent-catalog-store";
import { DialogHost } from "@/dialog-host";
import { useBotChatStore } from "@/bots/bot-chat-store";
import {
  selectedBotOf,
  selectedChannelOf,
  useBotsStore,
} from "@/bots/bots-store";
import { useChatGptAuthStore } from "@/bots/chatgpt-auth-store";
import { useConfigStore } from "@/config/config-store";
import { ConfigLoadError } from "@/config/ConfigLoadError";
import { useExplorerStore } from "@/files/explorer-store";
import {
  effectiveBotPanelTab,
  visibleBotPanelTabs,
} from "@/right-panel/bot-panel-tabs";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { Toaster } from "@/components/ui/sonner";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { TooltipProvider } from "@/components/ui/tooltip";
import { WIDE_LAYOUT_QUERY } from "@/hooks/layout-queries";
import { useMediaQuery } from "@/hooks/use-media-query";
import { errorMessage } from "@/lib/error-message";
import { handleTerminalExit } from "@/terminal/terminal-actions";
import { useTerminalStore } from "@/terminal/terminal-store";

import { TerminalWorkspace } from "@/terminal/TerminalWorkspace";
import { StatusBar } from "@/status-bar/StatusBar";
import { copy } from "@/ui-copy";
import { notifyAgentStatus } from "@/notifications/notify-agent-status";
import { notifyUpdate } from "@/updates/notify-update";
import { useUpdateStore } from "@/updates/update-store";
import { applyChangesVersion } from "@/changes/apply-changes-version";
import { applyWorktreeChange } from "@/watching/apply-worktree-change";
import { useWorktreeWatch } from "@/watching/use-worktree-watch";
import { useAppShortcuts } from "@/use-app-shortcuts";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import {
  NavigationPanel,
  NavigationRail,
  NavigationSidebar,
} from "@/navigation/NavigationSidebar";
import { useNavigationStore } from "@/navigation/navigation-store";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useQuitGuard } from "@/quit-guard";
import { watchTeam } from "@/team/team-store";

const REFRESH_ON_FOCUS_MS = 2000;
const RemoteProjectWorkbench = lazy(() =>
  import("@/remote/RemoteWorkbench").then((module) => ({
    default: module.RemoteProjectWorkbench,
  })),
);
const RemoteHostWorkspace = lazy(() =>
  import("@/remote/RemoteHostWorkspace").then((module) => ({
    default: module.RemoteHostWorkspace,
  })),
);

function App() {
  const activeView = useNavigationStore((state) => state.activeView);
  const remoteOpen = activeView === "remote";
  const selectedRemoteId = useRemoteProjectState((state) => state.selectedId);
  const remoteProject = useRemoteStore((state) =>
    activeView === "projects"
      ? state.checkouts.find((entry) => entry.id === selectedRemoteId)
      : undefined,
  );
  const localSuspended = remoteOpen || !!remoteProject;
  const selectedWorktreePath = useWorkspaceStore(
    (state) => state.selectedWorktreePath,
  );
  useWorktreeWatch(selectedWorktreePath);
  const wide = useMediaQuery(WIDE_LAYOUT_QUERY);
  const configLoaded = useConfigStore((state) => state.snapshot !== null);
  const configError = useConfigStore((state) => state.loadError);
  const panelCollapsed = useNavigationStore((state) => state.panelCollapsed);
  const drawerOpen = useNavigationStore((state) => state.drawerOpen);
  const setDrawerOpen = useNavigationStore((state) => state.setDrawerOpen);

  const toggleSidebar = useCallback(() => {
    useNavigationStore.getState().togglePanel(wide);
  }, [wide]);

  const toggleFilesPanel = useCallback(() => {
    const panel = useRightPanelStore.getState();
    if (useNavigationStore.getState().activeView === "bots") {
      if (panel.dockedOpen) {
        panel.toggle(true);
        return;
      }
      const bots = useBotsStore.getState();
      const tabs = visibleBotPanelTabs(
        selectedBotOf(bots) !== null,
        selectedChannelOf(bots) !== null,
      );
      const tab = effectiveBotPanelTab(tabs, panel.activeTab) ?? tabs[0];
      if (tab) panel.show(tab.id, true);
      return;
    }
    if (panel.dockedOpen && panel.workspaceSection === "files")
      panel.toggle(true);
    else panel.show("files", true);
  }, []);
  useAppShortcuts(toggleSidebar, toggleFilesPanel);
  useQuitGuard();
  // The team is read from the start, not only while its view is open: a session closed meanwhile still leaves it.
  useEffect(() => watchTeam(), []);

  useEffect(() => {
    Promise.all([
      useWorkspaceStore.getState().load(),
      useTerminalStore.getState().load(),
      useConfigStore.getState().load(),
      useAgentCatalogStore.getState().load(),
      useUpdateStore.getState().load(),
      useChatGptAuthStore.getState().load(),
    ]).catch((error: unknown) => {
      toast.error(copy.sidebar.loadError, { description: errorMessage(error) });
    });

    // Agents report through the hub. When it did not start, the person is told once and why.
    void commands.hubStatus().then((status) => {
      if (!status.listening)
        toast.error(copy.hubOff, { description: status.reason ?? undefined });
    });

    const unlistenExit = events.terminalExit.listen(({ payload }) => {
      handleTerminalExit(payload.id, payload.exitCode);
    });

    // A session an agent started through the backend appears in the list, not only one the screen made.
    const unlistenCreated = events.terminalCreated.listen(({ payload }) => {
      useTerminalStore.getState().added(payload.session);
    });

    // The backend closed a session on its own, such as a worker a coordinator released: its tab goes.
    const unlistenClosed = events.terminalClosed.listen(({ payload }) => {
      useTerminalStore.getState().dropClosed(payload.id);
    });

    const unlistenAgentStatus = events.agentStatusChanged.listen(
      ({ payload }) => {
        // Before the store takes the new status, so the notification can compare with the old one.
        void notifyAgentStatus(payload);
        useTerminalStore
          .getState()
          .setAgentState(payload.id, payload.harness, payload.status);
      },
    );

    // An agent or another program wrote files in the worktree on screen.
    const unlistenWorktree = events.worktreeChanged.listen(({ payload }) => {
      applyWorktreeChange(payload);
    });

    // The changed files of the worktree on screen, as the backend reads them.
    const unlistenChanges = events.worktreeChangesChanged.listen(
      ({ payload }) => {
        applyChangesVersion(payload);
      },
    );

    // An agent made a worktree: the sidebar lists it only once the screen reads the project again.
    const unlistenWorktreeCreated = events.worktreeCreated.listen(
      ({ payload }) => {
        void useWorkspaceStore.getState().refreshWorktrees(payload.repoId);
      },
    );

    // The config file is meant to be edited by hand, so changes can arrive at any time.
    const unlistenBrowser = events.browserStateChanged.listen(({ payload }) => {
      // A tab in its own window reports to that window. The main view only hears about the one it
      // has selected, to keep saying that it is in a window.
      const { state } = useBrowserStore.getState();
      if (!payload.state.detached || payload.state.page === state.page)
        useBrowserStore.getState().apply(payload.state);
    });

    const unlistenAgentBrowser = events.browserAgentActivity.listen(
      ({ payload }) => {
        useBrowserStore
          .getState()
          .noteAgentAction(payload.page, payload.agent, payload.summary);
      },
    );

    const unlistenPages = events.browserPagesChanged.listen(({ payload }) => {
      useBrowserStore.getState().applyPages(payload.pages);
    });
    const unlistenThumbnails = events.browserThumbnailChanged.listen(
      ({ payload }) => {
        useBrowserStore.getState().applyThumbnail(payload.page, payload.png);
      },
    );
    void useBrowserStore.getState().loadPages();

    const unlistenAgentReleased = events.browserAgentReleased.listen(() => {
      useBrowserStore.getState().releaseAgent();
    });
    const unlistenControl = events.browserControlChanged.listen(
      ({ payload }) => {
        useBrowserStore.getState().applyControl(payload.page, payload.holder);
      },
    );

    const unlistenEngine = events.browserEngineProgress.listen(
      ({ payload }) => {
        useBrowserStore.getState().applyEngineProgress(payload.progress);
      },
    );

    const unlistenChatGpt = events.chatGptAuthChanged.listen(({ payload }) => {
      useChatGptAuthStore.getState().apply(payload.status);
    });

    // A bot's reply comes in pieces while it is written; the chat shows them as they arrive.
    // A channel reports its status, and each message it saves, as it goes.
    const unlistenChannelStatus = events.channelStatus.listen(({ payload }) => {
      useBotChatStore.getState().status(payload.thread, {
        phase: payload.phase,
        author: payload.author,
        waiting: payload.waiting,
      });
    });
    const unlistenMessageAdded = events.chatMessageAdded.listen(
      ({ payload }) => {
        useBotChatStore.getState().added(payload.thread, payload.message);
      },
    );

    const unlistenBotReply = events.botReplyDelta.listen(({ payload }) => {
      useBotChatStore
        .getState()
        .delta(payload.thread, payload.author, payload.text);
    });

    // A bot's turns changed: the queue, the interrupted answers, and the conversation are read again.
    const unlistenBotTurns = events.botTurnsChanged.listen(({ payload }) => {
      useBotChatStore
        .getState()
        .turnsChanged(payload.thread)
        .catch((error: unknown) =>
          toast.error(copy.bots.chat.loadFailed, {
            description: errorMessage(error),
          }),
        );
    });

    const unlistenConfig = events.configChanged.listen(({ payload }) => {
      useConfigStore.getState().apply(payload.snapshot);
    });

    // The update check runs in the background; a new version is announced when it is found.
    const unlistenUpdate = events.updateStatusChanged.listen(({ payload }) => {
      notifyUpdate(payload.status);
      useUpdateStore.getState().apply(payload.status);
    });

    // Worktrees can change outside the app; coming back to the window is when it matters.
    let lastRefresh = 0;
    const refreshOnFocus = () => {
      if (Date.now() - lastRefresh < REFRESH_ON_FOCUS_MS) return;
      lastRefresh = Date.now();
      // Linked folders are read from disk when the tree is listed, so the tree comes before the worktrees.
      const workspace = useWorkspaceStore.getState();
      void workspace.refreshStructure().then(() => workspace.refreshAll());
      const selected = useWorkspaceStore.getState().selectedWorktreePath;
      if (selected && useExplorerStore.getState().trees[selected]) {
        void useExplorerStore.getState().refresh(selected);
      }
    };
    window.addEventListener("focus", refreshOnFocus);

    return () => {
      window.removeEventListener("focus", refreshOnFocus);
      void unlistenExit.then((unlisten) => unlisten());
      void unlistenCreated.then((unlisten) => unlisten());
      void unlistenClosed.then((unlisten) => unlisten());
      void unlistenAgentStatus.then((unlisten) => unlisten());
      void unlistenWorktree.then((unlisten) => unlisten());
      void unlistenChanges.then((unlisten) => unlisten());
      void unlistenWorktreeCreated.then((unlisten) => unlisten());
      void unlistenChatGpt.then((unlisten) => unlisten());
      void unlistenBotReply.then((unlisten) => unlisten());
      void unlistenBotTurns.then((unlisten) => unlisten());
      void unlistenChannelStatus.then((unlisten) => unlisten());
      void unlistenMessageAdded.then((unlisten) => unlisten());
      void unlistenConfig.then((unlisten) => unlisten());
      void unlistenUpdate.then((unlisten) => unlisten());
      void unlistenBrowser.then((unlisten) => unlisten());
      void unlistenAgentBrowser.then((unlisten) => unlisten());
      void unlistenPages.then((unlisten) => unlisten());
      void unlistenThumbnails.then((unlisten) => unlisten());
      void unlistenAgentReleased.then((unlisten) => unlisten());
      void unlistenControl.then((unlisten) => unlisten());
      void unlistenEngine.then((unlisten) => unlisten());
    };
  }, []);

  const panelVisible = wide && !panelCollapsed;
  // Settings decide how terminals look and behave, so nothing renders before the first snapshot.
  if (!configLoaded) {
    return configError ? <ConfigLoadError message={configError} /> : null;
  }

  return (
    <TooltipProvider delayDuration={400}>
      <div className="flex h-full bg-background text-foreground">
        <div className="flex shrink-0 max-[580px]:hidden">
          <NavigationRail
            wide={wide}
            panelVisible={wide ? panelVisible : drawerOpen}
          />
        </div>
        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          <div className="flex min-h-0 flex-1">
            {wide && panelVisible && <NavigationPanel />}
            <div className={localSuspended ? "hidden" : "contents"}>
              <TerminalWorkspace
                onToggleSidebar={toggleSidebar}
                suspended={localSuspended}
              />
            </div>
            {remoteOpen && (
              <Suspense fallback={null}>
                <RemoteHostWorkspace
                  onToggleSidebar={toggleSidebar}
                  hostsVisible={panelVisible || (!wide && drawerOpen)}
                />
              </Suspense>
            )}
            {remoteProject && (
              <Suspense fallback={null}>
                <RemoteProjectWorkbench
                  key={remoteProject.id}
                  entry={remoteProject}
                  onToggleSidebar={toggleSidebar}
                />
              </Suspense>
            )}
          </div>
          <StatusBar />
        </div>
      </div>

      {!wide && (
        <Sheet open={drawerOpen} onOpenChange={setDrawerOpen}>
          <SheetContent
            side="left"
            onOpenAutoFocus={(event) => {
              // Land on the current worktree, not on the first button (which would pop its tooltip).
              event.preventDefault();
              document
                .querySelector<HTMLElement>(
                  '[data-slot="sheet-content"] [aria-current="true"]',
                )
                ?.focus();
            }}
            className="gap-0 p-0 data-[side=left]:w-75 data-[side=left]:sm:max-w-75"
            showCloseButton={false}
          >
            <SheetTitle className="sr-only">{copy.sidebar.title}</SheetTitle>
            <NavigationSidebar
              wide={false}
              panelVisible
              onNavigate={() => setDrawerOpen(false)}
            />
          </SheetContent>
        </Sheet>
      )}

      <DialogHost />
      <Toaster position="bottom-right" />
    </TooltipProvider>
  );
}

export default App;
