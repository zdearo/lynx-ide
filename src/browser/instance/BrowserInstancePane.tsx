import type {
  KeyboardEvent as ReactKeyboardEvent,
  PointerEvent as ReactPointerEvent,
  ReactNode,
} from "react";
import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";

import type { BrowserInstanceInfo, BrowserTabState } from "@/bindings";
import type { BrowserShareMember } from "@/browser/registry/browser-sharing";
import { BrowserSurface } from "@/browser/surface/BrowserSurface";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { isMacPlatform } from "@/platform-shortcuts";
import { browserInstanceCopy } from "@/ui-copy/browser-instance";

import { BrowserFindBar } from "./BrowserFindBar";
import { BrowserInstanceBar } from "./BrowserInstanceBar";
import { BrowserInstanceTabs } from "./BrowserInstanceTabs";
import {
  BrowserPaneDetachedState,
  BrowserPaneEmptyState,
  BrowserPaneErrorState,
  BrowserPaneLoadingState,
  BrowserPaneRestoredState,
} from "./BrowserPaneStates";
import {
  BROWSER_VIEWPORT_PRESETS,
  nextBrowserZoom,
  type BrowserInstanceActions,
  type BrowserInstanceActionResult,
  type BrowserInstanceTarget,
  type BrowserViewportPreset,
} from "./browser-instance-actions";
import { isBlankAddress, orderedTabs } from "./browser-instance-tabs";

export type {
  BrowserInstanceActions,
  BrowserInstanceActionResult,
  BrowserInstanceTarget,
  BrowserViewportPreset,
} from "./browser-instance-actions";

export interface BrowserInstancePaneProps {
  instance: BrowserInstanceInfo;
  state: BrowserTabState | null;
  active: boolean;
  visible: boolean;
  actions: BrowserInstanceActions;
  targets?: BrowserInstanceTarget[];
  onActivate?: () => void;
  className?: string;
  /** Optional content between the navigation bar and the page (agent status, sharing). */
  slot?: ReactNode;
  /** Pins the pane to one tab (canvas node) and hides the tab strip and tab switching. */
  tabId?: string;
  /** The team members of the tab's worktree, for the per-tab sharing menu. */
  shareMembers?: readonly BrowserShareMember[];
  viewportPreset?: BrowserViewportPreset;
  onViewportPresetChange?: (preset: BrowserViewportPreset) => void;
  defaultViewportPreset?: BrowserViewportPreset;
  splitDropSelector?: string;
}

const copy = browserInstanceCopy.browserInstance;

function isEditableTarget(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    target.closest("input, textarea, [contenteditable='true']") !== null
  );
}

function isPersonalOwner(owner: BrowserInstanceInfo["owner"]): boolean {
  const kind: string = owner.kind;
  return kind === "personal";
}

export function BrowserInstancePane({
  instance,
  state,
  active,
  visible,
  actions,
  targets = [],
  onActivate,
  className,
  slot,
  shareMembers = [],
  viewportPreset,
  onViewportPresetChange,
  defaultViewportPreset = "responsive",
  splitDropSelector,
  tabId,
}: BrowserInstancePaneProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const addressInputRef = useRef<HTMLInputElement>(null);
  const pendingNewTabFocusRef = useRef(false);
  const activeRef = useRef(active);
  const onActivateRef = useRef(onActivate);
  const activationPendingRef = useRef(false);
  const interactionInsideRef = useRef(false);
  const [internalPreset, setInternalPreset] = useState<BrowserViewportPreset>(
    defaultViewportPreset,
  );
  const [findTabId, setFindTabId] = useState<string | null>(null);
  const [findFocusRequest, setFindFocusRequest] = useState(0);
  const generatedId = useId();
  const paneId = `browser-pane-${generatedId.replace(/[^a-zA-Z0-9_-]/g, "")}`;
  const mac = isMacPlatform();
  const preset = viewportPreset ?? internalPreset;

  useLayoutEffect(() => {
    activeRef.current = active;
  }, [active]);

  useLayoutEffect(() => {
    onActivateRef.current = onActivate;
  }, [onActivate]);

  const tabs = useMemo(() => orderedTabs(instance), [instance]);
  const singleTab = tabId !== undefined;
  const instanceTabId =
    instance.selectedTabId !== null &&
    tabs.some((tab) => tab.id === instance.selectedTabId)
      ? instance.selectedTabId
      : null;
  const stateTabId =
    state !== null &&
    state.instanceId === instance.id &&
    tabs.some((tab) => tab.id === state.tabId)
      ? state.tabId
      : null;
  const fallbackTabId =
    instanceTabId ??
    stateTabId ??
    tabs.find((tab) => tab.selected)?.id ??
    tabs[0]?.id ??
    null;
  const selectedTabId =
    tabId !== undefined
      ? tabs.some((tab) => tab.id === tabId)
        ? tabId
        : null
      : fallbackTabId;
  const selectedTab =
    selectedTabId === null
      ? null
      : (tabs.find((tab) => tab.id === selectedTabId) ?? null);
  const selectedState =
    state !== null &&
    selectedTabId !== null &&
    state.instanceId === instance.id &&
    state.tabId === selectedTabId
      ? state
      : null;
  const page = selectedState?.page ?? null;
  const detached = selectedState?.detached === true;
  const loading = selectedState?.loading === true;
  const error = selectedState?.error ?? null;
  const canUsePage =
    page !== null &&
    selectedState !== null &&
    selectedState.open &&
    !selectedState.detached;
  const agentViewport = selectedState?.viewport ?? null;
  const surfaceViewport =
    agentViewport !== null
      ? { width: agentViewport.width, height: agentViewport.height }
      : preset === "responsive"
        ? undefined
        : BROWSER_VIEWPORT_PRESETS[preset];

  const activate = useCallback(() => {
    if (activeRef.current || activationPendingRef.current) return;
    activationPendingRef.current = true;
    onActivateRef.current?.();
    queueMicrotask(() => {
      activationPendingRef.current = false;
    });
  }, []);

  const fire = (result: BrowserInstanceActionResult) => {
    if (result && typeof result.then === "function") {
      void Promise.resolve(result).catch(() => {});
    }
  };

  const activateThen = (action: () => void) => {
    if (!activeRef.current) activate();
    action();
  };

  const closeFind = useCallback(() => {
    setFindTabId(null);
    requestAnimationFrame(() => {
      if (!activeRef.current) return;
      rootRef.current
        ?.querySelector<HTMLTextAreaElement>(
          "[data-browser-surface-frame] textarea",
        )
        ?.focus({ preventScroll: true });
    });
  }, []);

  const openFind = useCallback(() => {
    if (!canUsePage || page === null || selectedTabId === null) return;
    if (!activeRef.current) activate();
    setFindTabId(selectedTabId);
    setFindFocusRequest((current) => current + 1);
  }, [activate, canUsePage, page, selectedTabId]);

  const findVisible =
    findTabId !== null &&
    findTabId === selectedTabId &&
    canUsePage &&
    page !== null &&
    !detached &&
    active &&
    visible;

  const createTab = (url: string | null, focusAddress: boolean) => {
    if (!activeRef.current) activate();
    const wantsFocus = focusAddress && !singleTab;
    if (wantsFocus) pendingNewTabFocusRef.current = true;
    const result = actions.createTab(instance.id, url, true);
    if (result && typeof result.then === "function") {
      void Promise.resolve(result).catch(() => {
        if (wantsFocus) pendingNewTabFocusRef.current = false;
      });
    }
  };

  const focusAddress = useCallback(() => {
    const input = addressInputRef.current;
    if (!input || input.disabled) return;
    input.focus({ preventScroll: true });
    input.select();
  }, []);

  useEffect(() => {
    const outside = (event: Event) => {
      const root = rootRef.current;
      if (!root) return;
      const target = event.target;
      if (target instanceof Node && !root.contains(target)) {
        interactionInsideRef.current = false;
        pendingNewTabFocusRef.current = false;
      }
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside, true);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside, true);
    };
  }, []);

  useEffect(() => {
    if (!pendingNewTabFocusRef.current) return;
    if (!visible) {
      pendingNewTabFocusRef.current = false;
      return;
    }
    if (!active) return;
    if (
      selectedState === null ||
      !selectedState.open ||
      selectedState.page === null
    ) {
      return;
    }
    pendingNewTabFocusRef.current = false;
    requestAnimationFrame(() => {
      if (!activeRef.current) return;
      const root = rootRef.current;
      const input = addressInputRef.current;
      if (!root || !input || input.disabled) return;
      const activeElement = document.activeElement;
      const inside =
        interactionInsideRef.current ||
        activeElement === null ||
        activeElement === document.body ||
        root.contains(activeElement);
      if (!inside) return;
      focusAddress();
    });
  }, [active, visible, selectedState, focusAddress]);

  const handlePointerDownCapture = (
    event: ReactPointerEvent<HTMLDivElement>,
  ) => {
    interactionInsideRef.current = true;
    pendingNewTabFocusRef.current = false;
    if (active) return;
    const target = event.target;
    if (
      target instanceof Element &&
      target.closest("[data-browser-surface-frame]") !== null
    ) {
      return;
    }
    activate();
  };

  const handleKeyDownCapture = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (
      !activeRef.current ||
      event.defaultPrevented ||
      event.nativeEvent.isComposing ||
      event.nativeEvent.keyCode === 229
    ) {
      return;
    }
    const primary = mac
      ? event.metaKey && !event.ctrlKey && !event.altKey
      : event.ctrlKey && !event.metaKey && !event.altKey;
    const key = event.key.toLowerCase();
    const consume = () => {
      event.preventDefault();
      event.stopPropagation();
    };
    if (
      event.key === "Escape" &&
      findVisible &&
      event.target !== addressInputRef.current
    ) {
      consume();
      closeFind();
      return;
    }
    if (primary && !event.shiftKey && key === "f") {
      if (!canUsePage || page === null) return;
      consume();
      openFind();
      return;
    }
    if (primary && canUsePage && page !== null) {
      if (key === "=" || key === "+" || event.code === "NumpadAdd") {
        consume();
        activateThen(() =>
          fire(
            actions.setZoom(
              page,
              nextBrowserZoom(selectedState?.zoomPercent ?? 100, 1),
            ),
          ),
        );
        return;
      }
      if (key === "-" || key === "_" || event.code === "NumpadSubtract") {
        consume();
        activateThen(() =>
          fire(
            actions.setZoom(
              page,
              nextBrowserZoom(selectedState?.zoomPercent ?? 100, -1),
            ),
          ),
        );
        return;
      }
      if (key === "0") {
        consume();
        activateThen(() => fire(actions.setZoom(page, 100)));
        return;
      }
    }
    if (primary && key === "l") {
      consume();
      focusAddress();
      return;
    }
    if (primary && event.shiftKey && (key === "t" || key === "w")) {
      consume();
      return;
    }
    if (primary && !event.shiftKey && key === "t") {
      consume();
      createTab(null, true);
      return;
    }
    if (primary && !event.shiftKey && key === "w") {
      if (!selectedTabId) return;
      consume();
      activateThen(() => fire(actions.closeTab(selectedTabId)));
      return;
    }
    if (primary && key === "r") {
      if (!canUsePage || page === null) return;
      consume();
      activateThen(() => fire(actions.reload(page, event.shiftKey)));
      return;
    }
    if (event.key === "F5") {
      if (!canUsePage || page === null) return;
      consume();
      activateThen(() => fire(actions.reload(page, event.shiftKey)));
      return;
    }
    if (
      mac &&
      primary &&
      canUsePage &&
      page !== null &&
      (key === "[" || key === "]")
    ) {
      if (key === "[" && selectedState?.canGoBack) {
        consume();
        activateThen(() => fire(actions.goBack(page)));
        return;
      }
      if (key === "]" && selectedState?.canGoForward) {
        consume();
        activateThen(() => fire(actions.goForward(page)));
        return;
      }
    }
    if (event.altKey && !primary && page !== null && canUsePage) {
      if (event.key === "ArrowLeft" && selectedState?.canGoBack) {
        consume();
        activateThen(() => fire(actions.goBack(page)));
        return;
      }
      if (event.key === "ArrowRight" && selectedState?.canGoForward) {
        consume();
        activateThen(() => fire(actions.goForward(page)));
        return;
      }
    }
    if (
      event.key === "Escape" &&
      canUsePage &&
      loading &&
      page !== null &&
      !isEditableTarget(event.target)
    ) {
      consume();
      activateThen(() => fire(actions.stop(page)));
    }
  };

  const handleViewportPreset = (next: BrowserViewportPreset) => {
    if (viewportPreset === undefined) setInternalPreset(next);
    onViewportPresetChange?.(next);
  };

  const restoredTab =
    selectedTab !== null &&
    (selectedState === null
      ? selectedTab.page === null
      : !selectedState.open ||
        (selectedState.page === null &&
          !selectedState.loading &&
          selectedTab.page === null));
  const newTab =
    page !== null &&
    !detached &&
    error === null &&
    !loading &&
    isBlankAddress(selectedState?.url ?? selectedTab?.url ?? "");

  let body: ReactNode;
  if (!selectedTab) {
    body = <BrowserPaneEmptyState onNewTab={() => createTab(null, true)} />;
  } else if (detached) {
    body = (
      <BrowserPaneDetachedState
        onAttach={() => {
          if (page !== null) activateThen(() => fire(actions.attach(page)));
        }}
      />
    );
  } else if (error !== null) {
    body = (
      <BrowserPaneErrorState
        message={error}
        onRetry={() => {
          activateThen(() => {
            if (page !== null) fire(actions.reload(page, false));
            else fire(actions.openRestoredTab(selectedTab.id));
          });
        }}
      />
    );
  } else if (restoredTab) {
    body = (
      <BrowserPaneRestoredState
        title={selectedTab.title || copy.tabs.untitled}
        url={selectedState?.url ?? selectedTab.url}
        onRestore={() =>
          activateThen(() => fire(actions.openRestoredTab(selectedTab.id)))
        }
      />
    );
  } else if (page === null) {
    body = (
      <BrowserPaneLoadingState
        label={selectedState?.open ? copy.states.loading : copy.states.opening}
      />
    );
  } else {
    body = (
      <div
        data-browser-surface-frame=""
        className="relative flex min-h-0 min-w-0 flex-1"
      >
        <BrowserSurface
          page={page}
          active={active}
          visible={visible}
          viewport={surfaceViewport}
          onActivate={activate}
          className="size-full"
        />
        {newTab && (
          <div className="pointer-events-none absolute inset-0 flex items-center justify-center bg-background px-6 text-center">
            <div className="pointer-events-auto grid max-w-sm justify-items-center gap-2">
              <h2 className="text-ui font-semibold">{copy.states.newTab}</h2>
              <p className="text-nested text-muted-foreground">
                {copy.states.newTabHint}
              </p>
              <Button
                type="button"
                size="sm"
                variant="outline"
                onClick={() => {
                  if (!activeRef.current) activate();
                  focusAddress();
                }}
              >
                {copy.states.focusAddress}
              </Button>
            </div>
          </div>
        )}
      </div>
    );
  }

  const showLoadingOverlay =
    page !== null && !detached && error === null && loading;
  const panelLabelledBy =
    !singleTab && selectedTabId !== null
      ? `${paneId}-tab-${selectedTabId}`
      : undefined;

  return (
    <div
      ref={rootRef}
      data-browser-instance-pane={instance.id}
      data-browser-profile={instance.profileId}
      onPointerDownCapture={handlePointerDownCapture}
      onFocusCapture={() => {
        interactionInsideRef.current = true;
      }}
      onPointerDown={(event) => event.stopPropagation()}
      onKeyDownCapture={handleKeyDownCapture}
      className={cn(
        "relative flex size-full min-h-0 min-w-0 flex-col overflow-hidden bg-background text-foreground",
        !visible && "invisible",
        className,
      )}
    >
      {!singleTab && (
        <BrowserInstanceTabs
          instance={instance}
          tabs={tabs}
          targets={targets}
          selectedTabId={selectedTabId}
          state={selectedState}
          active={active}
          paneId={paneId}
          actions={{
            ...actions,
            selectTab: (tabId) => {
              setFindTabId(null);
              fire(actions.selectTab(tabId));
            },
          }}
          onActivate={activate}
          onNewTab={() => createTab(null, true)}
          splitDropSelector={splitDropSelector}
        />
      )}
      <BrowserInstanceBar
        key={`${instance.id}:${selectedTabId ?? "none"}`}
        tab={selectedTab}
        state={selectedState}
        active={active}
        viewportPreset={preset}
        addressInputRef={addressInputRef}
        actions={actions}
        onActivate={activate}
        onViewportPreset={handleViewportPreset}
        canAssignAgent={!isPersonalOwner(instance.owner)}
        profileId={instance.profileId}
        shareMembers={shareMembers}
        onFind={openFind}
        onCloseTab={
          singleTab && selectedTabId !== null
            ? () => activateThen(() => fire(actions.closeTab(selectedTabId)))
            : undefined
        }
      />
      {findVisible && selectedTabId !== null && page !== null && (
        <BrowserFindBar
          key={`${selectedTabId}:${page}`}
          page={page}
          actions={actions}
          focusRequest={findFocusRequest}
          onClose={closeFind}
        />
      )}
      {slot}
      <div
        id={`${paneId}-panel`}
        role="tabpanel"
        aria-labelledby={panelLabelledBy}
        className="relative flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-background"
      >
        {body}
        {showLoadingOverlay && (
          <div
            role="progressbar"
            aria-label={copy.states.loading}
            className="pointer-events-none absolute inset-x-0 top-0 h-0.5 overflow-hidden bg-muted"
          >
            <div className="h-full w-1/3 animate-pulse rounded-full bg-live motion-reduce:animate-none" />
          </div>
        )}
      </div>
    </div>
  );
}
