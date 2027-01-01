import { useEffect, useMemo } from "react";
import { HandGrabbingIcon } from "@phosphor-icons/react";

import { commands, type BrowserInstanceInfo, type PageOwner } from "@/bindings";
import { browserShareMembers } from "@/browser/registry/browser-sharing";
import { useBrowserStore } from "@/browser/browser-store";
import { useBrowserReveal } from "@/browser/hub/browser-reveal";
import { EngineProgressBar } from "@/browser/EngineProgressBar";
import { HostEngineGate } from "@/browser/HostEngineGate";
import {
  BrowserInstancePane,
  type BrowserInstanceActions,
  type BrowserInstanceTarget,
} from "@/browser/instance/BrowserInstancePane";
import { PagePrivacySection } from "@/browser/instance/PagePrivacySection";
import { Button } from "@/components/ui/button";
import { useTeamMembersOf } from "@/team/team-store";
import { unwrap } from "@/lib/ipc-result";
import { cn } from "@/lib/utils";
import { copy as appCopy } from "@/ui-copy";
import { browserInstanceCopy } from "@/ui-copy/browser-instance";
import { browserRegistryCopy } from "@/ui-copy/browser-registry";

import { normalizeBrowserAddress } from "./browser-registry-address";
import { useBrowserRegistry } from "./browser-registry-store";

const copy = browserRegistryCopy.browserRegistry;
const paneCopy = browserInstanceCopy.browserInstance;

export interface ConnectedBrowserPaneProps {
  instanceId: string;
  /** Pins the pane to one tab (canvas node); omitted keeps the multi-tab instance view. */
  tabId?: string;
  active: boolean;
  visible: boolean;
  onActivate?: () => void;
  className?: string;
}

function sameOwner(a: PageOwner, b: PageOwner): boolean {
  if (a.kind !== b.kind) return false;
  switch (a.kind) {
    case "personal":
      return b.kind === "personal";
    case "workspace":
      return b.kind === "workspace" && a.worktreePath === b.worktreePath;
    case "bot":
      return b.kind === "bot" && a.id === b.id;
  }
  return false;
}

function instanceOfTab(tabId: string): BrowserInstanceInfo | null {
  const { instances } = useBrowserRegistry.getState();
  return (
    instances.find((instance) =>
      instance.tabs.some((tab) => tab.id === tabId),
    ) ?? null
  );
}

async function perform(action: () => Promise<void>): Promise<void> {
  useBrowserRegistry.getState().clearError();
  try {
    await action();
  } catch (error) {
    useBrowserRegistry.getState().setFailure(error);
  }
}

const tabOpenRequests = new Map<string, number>();

async function openTabState(tabId: string): Promise<void> {
  const request = (tabOpenRequests.get(tabId) ?? 0) + 1;
  tabOpenRequests.set(tabId, request);
  const previous = useBrowserRegistry.getState().states[tabId];
  const state = await unwrap(commands.browserTabOpen(tabId, false));
  if (tabOpenRequests.get(tabId) !== request || state.tabId !== tabId) return;
  const store = useBrowserRegistry.getState();
  if (store.states[tabId] !== previous) return;
  const owner = store.instances.find((instance) =>
    instance.tabs.some((tab) => tab.id === tabId),
  );
  if (owner === undefined || owner.id !== state.instanceId) return;
  store.applyTabState(state);
}

const ENGINE_NEEDED_KINDS = new Set([
  "browserEngineMissing",
  "browserEngineOutdated",
]);
let engineLoad: Promise<void> | null = null;

function loadEngineOnce(): Promise<void> {
  const browser = useBrowserStore.getState();
  if (browser.engine !== null) return Promise.resolve();
  if (engineLoad !== null) return engineLoad;
  engineLoad = browser
    .loadEngine()
    .catch(() => undefined)
    .finally(() => {
      engineLoad = null;
    });
  return engineLoad;
}

function engineErrorStillShowing(): boolean {
  const kind = useBrowserRegistry.getState().errorKind;
  return kind !== null && ENGINE_NEEDED_KINDS.has(kind);
}

function normalizedTabAddress(url: string | null | undefined): string | null {
  return typeof url === "string" && url.trim() !== ""
    ? normalizeBrowserAddress(url)
    : null;
}

async function createTabIn(
  instanceId: string,
  url: string | null | undefined,
  activate: boolean | undefined,
): Promise<string> {
  const tab = await unwrap(
    commands.browserTabCreate(
      instanceId,
      normalizedTabAddress(url),
      activate === true,
    ),
  );
  useBrowserRegistry.getState().applyTabCreated(tab);
  return tab.id;
}

const paneActions: BrowserInstanceActions = {
  createTab(instanceId, url, activate) {
    return perform(async () => {
      await createTabIn(instanceId, url, activate);
    });
  },

  selectTab(tabId) {
    return perform(() => openTabState(tabId));
  },

  closeTab(tabId) {
    return perform(async () => {
      await unwrap(commands.browserTabDelete(tabId));
    });
  },

  moveTab(tabId, targetInstanceId, position) {
    return perform(async () => {
      const store = useBrowserRegistry.getState();
      const source = instanceOfTab(tabId);
      const target =
        store.instances.find((instance) => instance.id === targetInstanceId) ??
        null;
      if (source === null) throw new Error(copy.tabNotFound);
      if (target === null) throw new Error(copy.instanceNotFound);
      if (
        !sameOwner(source.owner, target.owner) ||
        source.profileId !== target.profileId
      ) {
        throw new Error(copy.moveScope);
      }
      const moved = await unwrap(
        commands.browserTabMove(
          tabId,
          targetInstanceId,
          position === undefined ? null : position,
        ),
      );
      store.applyInstance(moved);
    });
  },

  splitTab(tabId) {
    return perform(async () => {
      const split = await unwrap(commands.browserTabSplit(tabId, null, null));
      useBrowserRegistry.getState().applyInstance(split);
    });
  },

  duplicateTab(tabId) {
    return perform(async () => {
      const duplicate = await unwrap(commands.browserTabDuplicate(tabId));
      useBrowserRegistry.getState().applyTabCreated(duplicate);
    });
  },

  openRestoredTab(tabId) {
    return perform(() => openTabState(tabId));
  },

  navigate(page, input) {
    return perform(async () => {
      const address = normalizeBrowserAddress(input);
      await unwrap(commands.browserPageNavigate(page, address));
    });
  },

  goBack(page) {
    return perform(async () => {
      await unwrap(commands.browserPageBack(page));
    });
  },

  goForward(page) {
    return perform(async () => {
      await unwrap(commands.browserPageForward(page));
    });
  },

  reload(page, ignoreCache) {
    return perform(async () => {
      await unwrap(commands.browserPageReload(page, ignoreCache ?? false));
    });
  },

  stop(page) {
    return perform(async () => {
      await unwrap(commands.browserPageStop(page));
    });
  },

  findInPage(page, text, forward, matchCase, findNext) {
    return perform(async () => {
      await unwrap(
        commands.browserPageFind(page, text, forward, matchCase, findNext),
      );
    });
  },

  stopFind(page) {
    return perform(async () => {
      await unwrap(commands.browserPageStopFind(page));
    });
  },

  setZoom(page, percent) {
    return perform(async () => {
      await unwrap(commands.browserPageSetZoom(page, percent));
    });
  },

  setMuted(page, muted) {
    return perform(async () => {
      await unwrap(commands.browserPageSetMuted(page, muted));
    });
  },

  detach(page) {
    return perform(async () => {
      await unwrap(commands.browserPageDetach(page));
    });
  },

  attach(page) {
    return perform(async () => {
      await unwrap(commands.browserPageAttach(page));
    });
  },

  takeControl(page) {
    return perform(async () => {
      await unwrap(commands.browserPageTakeControl(page));
    });
  },

  giveBack(page) {
    return perform(async () => {
      await unwrap(commands.browserPageHandBack(page));
    });
  },

  assignAgent(page) {
    return perform(async () => {
      const { instances, states } = useBrowserRegistry.getState();
      const tabState = Object.values(states).find(
        (state) => state.page === page,
      );
      const instance =
        (tabState === undefined
          ? undefined
          : instances.find((entry) => entry.id === tabState.instanceId)) ??
        instances.find((entry) => entry.tabs.some((tab) => tab.page === page));
      if (
        tabState?.owner.kind === "personal" ||
        instance?.owner.kind === "personal"
      ) {
        throw new Error(copy.personalAgent);
      }
      await unwrap(commands.browserPageAssignAgent(page));
    });
  },

  shareTab(tabId, memberId) {
    return perform(async () => {
      await unwrap(commands.browserTabShare(tabId, memberId));
    });
  },

  revokeTab(tabId, memberId) {
    return perform(async () => {
      await unwrap(commands.browserTabRevoke(tabId, memberId));
    });
  },

  clearViewport(page) {
    return perform(async () => {
      await unwrap(commands.browserPageClearViewport(page));
    });
  },
};

function selectedInstanceTab(
  instance: BrowserInstanceInfo,
): BrowserInstanceInfo["tabs"][number] | null {
  const tabs = [...instance.tabs].sort(
    (a, b) => a.position - b.position || a.id.localeCompare(b.id),
  );
  if (instance.selectedTabId !== null) {
    const match = tabs.find((tab) => tab.id === instance.selectedTabId);
    if (match) return match;
  }
  return tabs.find((tab) => tab.selected) ?? tabs[0] ?? null;
}

export function ConnectedBrowserPane({
  instanceId,
  tabId,
  active,
  visible,
  onActivate,
  className,
}: ConnectedBrowserPaneProps) {
  const canvasMode = tabId !== undefined;
  const instance = useBrowserRegistry(
    (state) => state.instances.find((entry) => entry.id === instanceId) ?? null,
  );
  const instances = useBrowserRegistry((state) => state.instances);
  const loading = useBrowserRegistry((state) => state.loading);
  const error = useBrowserRegistry((state) => state.error);
  const errorKind = useBrowserRegistry((state) => state.errorKind);
  const loadSnapshot = useBrowserRegistry((state) => state.loadSnapshot);
  const clearError = useBrowserRegistry((state) => state.clearError);

  const selectedTab = useMemo(() => {
    if (instance === null) return null;
    if (tabId !== undefined) {
      return instance.tabs.find((tab) => tab.id === tabId) ?? null;
    }
    return selectedInstanceTab(instance);
  }, [instance, tabId]);
  const selectedTabId = selectedTab?.id ?? null;
  const selectedState = useBrowserRegistry((state) => {
    if (selectedTabId === null) return null;
    const tabState = state.states[selectedTabId];
    if (
      tabState === undefined ||
      tabState.instanceId !== instanceId ||
      tabState.tabId !== selectedTabId
    ) {
      return null;
    }
    return tabState;
  });
  const selectedPage = selectedState?.page ?? null;
  const agentAction = useBrowserRegistry((state) =>
    selectedPage === null ? null : (state.agentActions?.[selectedPage] ?? null),
  );
  const ownerWorktree =
    instance?.owner.kind === "workspace" ? instance.owner.worktreePath : null;
  const teamMembers = useTeamMembersOf(ownerWorktree);
  const shareMembers = useMemo(
    () =>
      instance === null ? [] : browserShareMembers(instance.owner, teamMembers),
    [instance, teamMembers],
  );

  const actions = useMemo<BrowserInstanceActions>(() => {
    if (!canvasMode) return paneActions;
    return {
      ...paneActions,
      createTab(instanceId, url, activate) {
        return perform(async () => {
          const newTabId = await createTabIn(instanceId, url, activate);
          const owner =
            useBrowserRegistry
              .getState()
              .instances.find((entry) => entry.id === instanceId)?.owner ??
            null;
          const worktreePath =
            owner !== null && owner.kind === "workspace"
              ? owner.worktreePath
              : null;
          if (worktreePath !== null) {
            useBrowserReveal
              .getState()
              .reveal(worktreePath, instanceId, newTabId);
          }
        });
      },
    };
  }, [canvasMode]);

  const targets = useMemo<BrowserInstanceTarget[]>(() => {
    if (canvasMode || instance === null) return [];
    return instances
      .filter(
        (other) =>
          other.id !== instance.id &&
          sameOwner(other.owner, instance.owner) &&
          other.profileId === instance.profileId,
      )
      .map((other) => ({
        id: other.id,
        title: other.title || paneCopy.tabs.untitled,
      }));
  }, [canvasMode, instance, instances]);

  const noticesVisible = active && visible;

  if (instance === null) {
    return (
      <div
        className={cn(
          "flex size-full min-h-0 min-w-0 flex-col items-center justify-center bg-background px-6 text-center text-foreground",
          !visible && "invisible",
          className,
        )}
      >
        <div
          role={loading ? "status" : "alert"}
          className="grid max-w-sm justify-items-center gap-2"
        >
          <h2 className="text-ui font-semibold">
            {loading ? copy.loading : copy.missing}
          </h2>
          {noticesVisible && error !== null && (
            <p className="wrap-anywhere text-nested text-muted-foreground">
              {error}
            </p>
          )}
          {noticesVisible && !loading && (
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() => void loadSnapshot()}
            >
              {copy.retry}
            </Button>
          )}
        </div>
      </div>
    );
  }

  const engineNeeded =
    noticesVisible && errorKind === "browserEngineMissing"
      ? "missing"
      : noticesVisible && errorKind === "browserEngineOutdated"
        ? "outdated"
        : null;
  const personal =
    instance.owner.kind === "personal" ||
    selectedState?.owner.kind === "personal";
  const holding = selectedState?.holder === "person";
  const agentTabActive =
    noticesVisible &&
    !personal &&
    selectedTab !== null &&
    selectedState !== null &&
    selectedPage !== null &&
    selectedState.open &&
    !selectedState.detached &&
    selectedState.error === null &&
    (selectedState.agentPage ||
      selectedTab.agentPage ||
      selectedState.ownerSessionId !== null ||
      selectedState.sharedMemberIds.length > 0);
  const agentSlot =
    agentTabActive && engineNeeded === null && selectedPage !== null ? (
      <>
        {holding ? (
          <div
            role="status"
            data-browser-control="person"
            title={appCopy.browser.control.inHand}
            className="flex h-8 shrink-0 items-center gap-1.5 border-b border-hairline bg-accent px-3 text-meta text-foreground"
          >
            <HandGrabbingIcon
              aria-hidden="true"
              className="size-3.5 shrink-0"
            />
            <span className="min-w-0 truncate">
              {appCopy.browser.control.inHandShort}
            </span>
          </div>
        ) : (
          agentAction !== null && (
            <div
              role="status"
              data-browser-activity={agentAction.agent}
              title={appCopy.browser.inControl(agentAction.agent)}
              className="flex h-8 shrink-0 items-center gap-1.5 border-b border-hairline bg-agent/15 px-3 text-meta text-foreground"
            >
              <span
                aria-hidden="true"
                className="size-1.5 shrink-0 animate-pulse rounded-full bg-live motion-reduce:animate-none"
              />
              <span className="min-w-0 truncate">
                {appCopy.browser.inControl(agentAction.agent)} ·{" "}
                {agentAction.summary}
              </span>
            </div>
          )
        )}
        <PagePrivacySection
          key={`${selectedPage}:${String(selectedState?.agentReadsPage ?? true)}`}
          page={selectedPage}
          agentReadsPage={selectedState?.agentReadsPage ?? true}
        />
      </>
    ) : null;

  return (
    <div
      className={cn(
        "relative flex size-full min-h-0 min-w-0 overflow-hidden bg-background text-foreground",
        !visible && "invisible",
        className,
      )}
    >
      <BrowserInstancePane
        instance={instance}
        tabId={tabId}
        state={selectedState}
        active={active}
        visible={visible}
        actions={actions}
        targets={targets}
        onActivate={onActivate}
        shareMembers={shareMembers}
        slot={agentSlot}
      />
      {engineNeeded !== null ? (
        <EngineRecovery outdated={engineNeeded === "outdated"} />
      ) : noticesVisible && error !== null ? (
        <div
          role="alert"
          className="absolute inset-x-3 bottom-3 z-20 flex items-start gap-2 rounded-lg border border-destructive/30 bg-card px-3 py-2 text-ui text-destructive shadow-sm"
        >
          <div className="min-w-0 flex-1">
            <p className="font-medium">{copy.errorTitle}</p>
            <p className="wrap-anywhere text-nested">{error}</p>
          </div>
          <Button type="button" size="xs" variant="ghost" onClick={clearError}>
            {copy.dismiss}
          </Button>
        </div>
      ) : null}
      {noticesVisible && ownerWorktree !== null && (
        <HostEngineGate key={ownerWorktree} worktreePath={ownerWorktree} />
      )}
    </div>
  );
}

function EngineRecovery({ outdated }: { outdated: boolean }) {
  const engineBusy = useBrowserStore((state) => state.engineBusy);
  const engineError = useBrowserStore((state) => state.engineError);
  const installEngine = useBrowserStore((state) => state.installEngine);
  const text = copy.engine;

  useEffect(() => {
    let cancelled = false;
    void loadEngineOnce().then(() => {
      if (cancelled) return;
      const status = useBrowserStore.getState();
      if (status.engine?.state === "ready" && engineErrorStillShowing()) {
        useBrowserRegistry.getState().clearError();
      }
    });
    return () => {
      cancelled = true;
    };
  }, []);

  const install = async () => {
    if (useBrowserStore.getState().engineBusy) return;
    await installEngine(outdated);
    const browser = useBrowserStore.getState();
    if (
      browser.engineError === null &&
      browser.engine?.state === "ready" &&
      engineErrorStillShowing()
    ) {
      useBrowserRegistry.getState().clearError();
    }
  };

  return (
    <div className="absolute inset-0 z-30 flex items-center justify-center bg-background px-6 text-center">
      <div className="grid max-w-sm justify-items-center gap-2">
        <div role="status">
          <h2 className="text-ui font-semibold">
            {outdated ? text.outdatedTitle : text.missingTitle}
          </h2>
          <p className="mt-1 text-nested text-muted-foreground">
            {outdated ? text.outdatedBody : text.missingBody}
          </p>
        </div>
        {engineBusy ? (
          <div className="mt-1 w-full text-left">
            <EngineProgressBar />
          </div>
        ) : (
          <div className="mt-1">
            <Button type="button" size="sm" onClick={() => void install()}>
              {engineError !== null
                ? text.retry
                : outdated
                  ? text.update
                  : text.install}
            </Button>
          </div>
        )}
        {engineError !== null && (
          <p
            role="alert"
            className="wrap-anywhere text-nested text-destructive"
          >
            {engineError}
          </p>
        )}
      </div>
    </div>
  );
}
