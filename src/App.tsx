import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { toast } from "sonner";

import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

import {
  commands,
  events,
  type WorktreeChanged,
  type WorktreeChangesChanged,
} from "@/bindings";
import { useBrowserStore } from "@/browser/browser-store";
import { useBrowserRegistrySync } from "@/browser/registry/browser-registry-store";
import { useAgentCatalogStore } from "@/agents/agent-catalog-store";
import { DialogHost } from "@/dialog-host";
import { invalidateBotActivity } from "@/bots/activity/bot-activity-store";
import { useBotChatStore } from "@/bots/bot-chat-store";
import { useBotInspector } from "@/bots/bot-inspector-store";
import { useBotsStore } from "@/bots/bots-store";
import { useChatStore } from "@/chat/chat-store";
import { useChatGptAuthStore } from "@/bots/chatgpt-auth-store";
import { useConfigStore } from "@/config/config-store";
import { ConfigLoadError } from "@/config/ConfigLoadError";
import { isMockBackend } from "@/dev/mock-mode";
import { useExplorerStore } from "@/files/explorer-store";
import { useWorkAreaStore } from "@/work-area/work-area-store";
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
import { windowScopeCopy } from "@/ui-copy/window-scope";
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
import { TopStrip } from "@/navigation/TopStrip";
import { useNavigationStore } from "@/navigation/navigation-store";
import { closeSecondaryWindow, useQuitGuard } from "@/quit-guard";
import { watchTeam } from "@/team/team-store";
import { claimsOfWindow } from "@/windows/window-ownership";
import { WorkWindowContent } from "@/windows/WorkWindowContent";
import { WindowStartupError } from "@/windows/WindowStartupError";
import { workWindowContent } from "@/windows/work-window-content";
import { startWindowFocusTracking } from "@/windows/window-focus";
import { startWindow } from "@/windows/window-startup";
import {
  isMainWindowLabel,
  MAIN_WINDOW_LABEL,
} from "@/windows/window-identity";
import { useWindowStore } from "@/windows/window-store";

const REFRESH_ON_FOCUS_MS = 2000;

/** The real window target for window-scoped events; null in the single-window mock or outside Tauri. */
function currentWebviewTarget() {
  if (isMockBackend()) return null;
  try {
    return getCurrentWebviewWindow();
  } catch {
    return null;
  }
}

const RemoteHostWorkspace = lazy(() =>
  import("@/remote/RemoteHostWorkspace").then((module) => ({
    default: module.RemoteHostWorkspace,
  })),
);
const BrowserHub = lazy(() =>
  import("@/browser/hub/BrowserHub").then((module) => ({
    default: module.BrowserHub,
  })),
);

function App() {
  const activeView = useNavigationStore((state) => state.activeView);
  const remoteOpen = activeView === "remote";
  const browsersOpen = activeView === "browsers";
  useBrowserRegistrySync();
  const selectedWorktreePath = useWorkspaceStore(
    (state) => state.selectedWorktreePath,
  );
  const wide = useMediaQuery(WIDE_LAYOUT_QUERY);
  const configLoaded = useConfigStore((state) => state.snapshot !== null);
  const configError = useConfigStore((state) => state.loadError);
  const panelCollapsed = useNavigationStore((state) => state.panelCollapsed);
  const drawerOpen = useNavigationStore((state) => state.drawerOpen);
  const setDrawerOpen = useNavigationStore((state) => state.setDrawerOpen);
  const windowLabel = useWindowStore((state) => state.label);
  const windows = useWindowStore((state) => state.windows);
  const bootstrapped = useWindowStore((state) => state.bootstrapped);
  const windowReady = useWindowStore((state) => state.ready);
  const secondary = !isMainWindowLabel(windowLabel);
  const claims = useMemo(
    () => (secondary ? claimsOfWindow(windows, windowLabel) : []),
    [secondary, windows, windowLabel],
  );
  const content = useMemo(
    () => (secondary ? workWindowContent(claims) : null),
    [secondary, claims],
  );
  const hadClaims = useRef(false);
  const [startupAttempt, setStartupAttempt] = useState(0);
  const [startupError, setStartupError] = useState<string | null>(null);
  useWorktreeWatch(secondary && !windowReady ? null : selectedWorktreePath);

  const toggleSidebar = useCallback(() => {
    const navigation = useNavigationStore.getState();
    if (navigation.activeView === "browsers" && wide) return;
    if (navigation.activeView === "bots" && useBotInspector.getState().drawer)
      useBotInspector.getState().closeDrawer();
    navigation.togglePanel(wide);
  }, [wide]);

  const toggleFilesPanel = useCallback(() => {
    if (useNavigationStore.getState().activeView === "bots") {
      const { selectedId, selectedChannelId } = useBotsStore.getState();
      if (
        !useNavigationStore.getState().drawerOpen &&
        (selectedId || selectedChannelId)
      ) {
        useBotInspector.getState().toggle();
      }
      return;
    }
    const area = useWorkAreaStore.getState();
    const path = useWorkspaceStore.getState().selectedWorktreePath;
    if (area.open && path && area.active[path] === "section:files")
      area.setOpen(false);
    else if (path) area.show(path, "files");
  }, []);
  useAppShortcuts(toggleSidebar, toggleFilesPanel);
  useQuitGuard();
  // The team is read from the start, not only while its view is open: a session closed meanwhile still leaves it.
  useEffect(() => watchTeam(), []);

  useEffect(() => {
    const label = useWindowStore.getState().label;
    const stopFocusTracking = startWindowFocusTracking(label);
    if (label !== MAIN_WINDOW_LABEL) {
      // A secondary window starts on the content it owns, not on whatever view the last window used.
      const navigation = useNavigationStore.getState();
      if (navigation.settingsOpen) navigation.closeSettings();
      useNavigationStore.setState({
        activeView: "projects",
        panelCollapsed: false,
        drawerOpen: false,
      });
    }
    void Promise.all([
      useAgentCatalogStore.getState().load(),
      useUpdateStore.getState().load(),
      useChatGptAuthStore.getState().load(),
    ]).catch((error: unknown) => {
      toast.error(copy.sidebar.loadError, { description: errorMessage(error) });
    });

    useChatStore
      .getState()
      .load()
      .catch((error: unknown) => {
        toast.error(copy.chat.loadFailed, { description: errorMessage(error) });
      });

    // Agents report through the hub. When it did not start, the person is told once and why.
    void commands.hubStatus().then((status) => {
      if (!status.listening)
        toast.error(copy.hubOff, { description: status.reason ?? undefined });
    });

    const unlistenExit = events.terminalExit.listen(({ payload }) => {
      handleTerminalExit(payload.id, payload.exitCode, payload.reconnectable);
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

    // The watcher targets each window, so a secondary window hears only about its own worktree.
    // The mock is single-window and keeps the global listeners, filtered to the active path.
    const webview = currentWebviewTarget();
    const onWorktreeChanged = ({ payload }: { payload: WorktreeChanged }) => {
      if (
        payload.worktreePath !==
        useWorkspaceStore.getState().selectedWorktreePath
      )
        return;
      applyWorktreeChange(payload);
    };
    const onChangesChanged = ({
      payload,
    }: {
      payload: WorktreeChangesChanged;
    }) => {
      if (
        payload.worktreePath !==
        useWorkspaceStore.getState().selectedWorktreePath
      )
        return;
      applyChangesVersion(payload);
    };
    // An agent or another program wrote files in the worktree on screen.
    const unlistenWorktree = webview
      ? events.worktreeChanged(webview).listen(onWorktreeChanged)
      : events.worktreeChanged.listen(onWorktreeChanged);

    // The changed files of the worktree on screen, as the backend reads them.
    const unlistenChanges = webview
      ? events.worktreeChangesChanged(webview).listen(onChangesChanged)
      : events.worktreeChangesChanged.listen(onChangesChanged);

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

    const unlistenBotActivity = events.botActivityChanged.listen(
      ({ payload }) => {
        invalidateBotActivity(payload.thread);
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
      stopFocusTracking();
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
      void unlistenBotActivity.then((unlisten) => unlisten());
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

  useEffect(() => {
    let cancelled = false;
    void startWindow({
      bootstrap: () => useWindowStore.getState().bootstrap(),
      loadWorkspace: () => useWorkspaceStore.getState().load(),
      loadConfig: async () => {
        await useConfigStore.getState().load();
        if (!useConfigStore.getState().snapshot) {
          throw new Error(
            useConfigStore.getState().loadError ??
              windowScopeCopy.startupConfigFailed,
          );
        }
      },
      loadTerminal: () => useTerminalStore.getState().load(),
      markReady: () => useWindowStore.getState().markReady(),
    }).catch((error: unknown) => {
      if (!cancelled) setStartupError(errorMessage(error));
    });
    return () => {
      cancelled = true;
    };
  }, [startupAttempt]);

  const retryStartup = useCallback(() => {
    setStartupError(null);
    useWindowStore.setState({ error: null });
    setStartupAttempt((attempt) => attempt + 1);
  }, []);

  // Returning the last claim to another window leaves this secondary window empty: it closes.
  useEffect(() => {
    if (!secondary) return;
    if (claims.length > 0) {
      hadClaims.current = true;
      return;
    }
    if (!windowReady || !hadClaims.current) return;
    hadClaims.current = false;
    void closeSecondaryWindow(windowLabel);
  }, [secondary, windowReady, claims.length, windowLabel]);

  const panelVisible = wide && !panelCollapsed && !browsersOpen;
  // A startup failure is visible and retryable; until bootstrap succeeds nothing is rendered.
  if (startupError) {
    return <WindowStartupError message={startupError} onRetry={retryStartup} />;
  }
  // Settings decide how terminals look and behave, so nothing renders before the first snapshot.
  if (!configLoaded) {
    return configError ? <ConfigLoadError message={configError} /> : null;
  }
  if (!bootstrapped) return null;
  if (secondary && !windowReady) return null;

  const workspaceFrame = (
    <WorkspaceFrame
      wide={wide}
      panelVisible={panelVisible}
      drawerOpen={drawerOpen}
      setDrawerOpen={setDrawerOpen}
      remoteOpen={remoteOpen}
      browsersOpen={browsersOpen}
      toggleSidebar={toggleSidebar}
    />
  );

  return (
    <TooltipProvider delayDuration={400}>
      {secondary ? (
        <div className="h-full bg-background text-foreground">
          <WorkWindowContent
            claims={claims}
            workspace={content?.hasWorkspace ? workspaceFrame : undefined}
          />
        </div>
      ) : (
        workspaceFrame
      )}
      <DialogHost />
      <Toaster position="bottom-right" />
    </TooltipProvider>
  );
}

function WorkspaceFrame({
  wide,
  panelVisible,
  drawerOpen,
  setDrawerOpen,
  remoteOpen,
  browsersOpen,
  toggleSidebar,
}: {
  wide: boolean;
  panelVisible: boolean;
  drawerOpen: boolean;
  setDrawerOpen: (open: boolean) => void;
  remoteOpen: boolean;
  browsersOpen: boolean;
  toggleSidebar: () => void;
}) {
  return (
    <>
      <div className="flex h-full flex-col bg-frame text-foreground">
        <TopStrip />
        <div className="flex min-h-0 flex-1">
          <div className="flex shrink-0 max-[580px]:hidden">
            <NavigationRail
              wide={wide}
              panelVisible={wide ? panelVisible : drawerOpen}
            />
          </div>
          <div className="flex min-h-0 min-w-0 flex-1 flex-col">
            <div className="flex min-h-0 flex-1 gap-1.5 pr-1.5 max-[580px]:pt-1.5 max-[580px]:pl-1.5">
              {wide && <NavigationPanel open={panelVisible} />}
              <TerminalWorkspace
                onToggleSidebar={toggleSidebar}
                suspended={remoteOpen || browsersOpen}
              />
              {remoteOpen && (
                <div className="surface-block flex min-w-0 flex-1">
                  <Suspense fallback={null}>
                    <RemoteHostWorkspace
                      onToggleSidebar={toggleSidebar}
                      hostsVisible={panelVisible || (!wide && drawerOpen)}
                    />
                  </Suspense>
                </div>
              )}
              {browsersOpen && (
                <div className="surface-block flex min-w-0 flex-1">
                  <Suspense fallback={null}>
                    <BrowserHub onToggleSidebar={toggleSidebar} />
                  </Suspense>
                </div>
              )}
            </div>
            <StatusBar />
          </div>
        </div>
      </div>

      {!wide && (
        <Sheet open={drawerOpen} onOpenChange={setDrawerOpen}>
          <SheetContent
            side="left"
            onEscapeKeyDown={(event) => {
              // The search closes first; the left drawer stays open.
              if (document.activeElement?.matches("[data-bot-thread-search]"))
                event.preventDefault();
            }}
            onOpenAutoFocus={(event) => {
              // Land on the current worktree, not on the first button (which would pop its tooltip).
              event.preventDefault();
              document
                .querySelector<HTMLElement>(
                  '[data-slot="sheet-content"] [aria-current="true"]',
                )
                ?.focus();
            }}
            className={`gap-0 p-0 ${
              browsersOpen
                ? "data-[side=left]:w-[2.875rem] data-[side=left]:sm:max-w-[2.875rem]"
                : "data-[side=left]:w-75 data-[side=left]:sm:max-w-75"
            }`}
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
    </>
  );
}

export default App;
