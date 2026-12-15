import type {
  DragEvent as ReactDragEvent,
  FocusEvent as ReactFocusEvent,
  KeyboardEvent as ReactKeyboardEvent,
  PointerEvent as ReactPointerEvent,
} from "react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  SparkleIcon,
  SpinnerGapIcon,
  UsersThreeIcon,
} from "@phosphor-icons/react";

import type { BrowserInstanceInfo, BrowserTabState } from "@/bindings";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { DotsThreeIcon, PlusIcon, XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { isHarnessId } from "@/browser/browser-tabs";
import { cn } from "@/lib/utils";
import { isMacPlatform } from "@/platform-shortcuts";
import { browserInstanceCopy } from "@/ui-copy/browser-instance";

import {
  BROWSER_TAB_DRAG_MIME,
  type BrowserInstanceActions,
  type BrowserInstanceActionResult,
  type BrowserInstanceTarget,
} from "./browser-instance-actions";
import { isNoOpMove } from "./browser-instance-tabs";
import {
  activeBrowserTabDragPayload,
  activeBrowserTabDragSession,
  beginBrowserTabDrag,
  completeBrowserTabDrag,
  DEFAULT_SPLIT_DROP_SELECTOR,
  endBrowserTabDrag,
  subscribeBrowserTabDragEnd,
} from "./tab-drag";

type BrowserTabInfo = BrowserInstanceInfo["tabs"][number];

const copy = browserInstanceCopy.browserInstance;

function tabDomId(paneId: string, tabId: string): string {
  return `${paneId}-tab-${tabId}`;
}

function relatedTabId(target: EventTarget | null): string | null {
  if (!(target instanceof Element)) return null;
  const actions = target.closest<HTMLElement>("[data-browser-tab-actions]");
  if (actions?.dataset.browserTabActions) {
    return actions.dataset.browserTabActions;
  }
  const item = target.closest<HTMLElement>("[data-browser-tab-item]");
  return item?.dataset.browserTabItem ?? null;
}

function TabTeamMark({
  tabId,
  instanceId,
}: {
  tabId: string;
  instanceId: string;
}) {
  const state = useBrowserRegistry((current) => {
    const candidate = current.states[tabId];
    return candidate !== undefined &&
      candidate.tabId === tabId &&
      candidate.instanceId === instanceId
      ? candidate
      : null;
  });
  if (state === null) return null;
  const owner = state.ownerSessionId != null;
  const shared = state.sharedMemberIds?.length ?? 0;
  if (!owner && shared === 0) return null;
  const title = [
    owner ? copy.sharing.workerTab : null,
    shared > 0 ? copy.sharing.sharedCount(shared) : null,
  ]
    .filter((part) => part !== null)
    .join(" · ");
  return (
    <span
      data-browser-tab-team=""
      data-browser-tab-owner={owner ? "true" : undefined}
      data-browser-tab-shared={shared > 0 ? String(shared) : undefined}
      title={title}
      className="flex shrink-0 items-center gap-0.5 text-meta text-muted-foreground"
    >
      {owner && (
        <span
          aria-hidden="true"
          className="size-1.5 shrink-0 rounded-full bg-agent"
        />
      )}
      {shared > 0 && (
        <>
          <UsersThreeIcon aria-hidden="true" className="size-3" />
          <span className="tabular-nums">{shared}</span>
        </>
      )}
      <span className="sr-only">{title}</span>
    </span>
  );
}

function revealTabInStrip(strip: HTMLDivElement | null, tabId: string): void {
  if (!strip) return;
  let target: HTMLElement | null = null;
  const items = strip.querySelectorAll<HTMLElement>("[data-browser-tab-item]");
  for (const item of items) {
    if (item.dataset.browserTabItem === tabId) {
      target = item;
      break;
    }
  }
  if (!target) return;
  const stripRect = strip.getBoundingClientRect();
  const tabRect = target.getBoundingClientRect();
  if (tabRect.left < stripRect.left) {
    strip.scrollLeft -= stripRect.left - tabRect.left;
  } else if (tabRect.right > stripRect.right) {
    strip.scrollLeft += tabRect.right - stripRect.right;
  }
}

export interface BrowserInstanceTabsProps {
  instance: BrowserInstanceInfo;
  tabs: BrowserTabInfo[];
  targets: BrowserInstanceTarget[];
  selectedTabId: string | null;
  state: BrowserTabState | null;
  active: boolean;
  paneId: string;
  actions: BrowserInstanceActions;
  onActivate: () => void;
  onNewTab: () => void;
  splitDropSelector?: string;
}

export function BrowserInstanceTabs({
  instance,
  tabs,
  targets,
  selectedTabId,
  state,
  active,
  paneId,
  actions,
  onActivate,
  onNewTab,
  splitDropSelector = DEFAULT_SPLIT_DROP_SELECTOR,
}: BrowserInstanceTabsProps) {
  const stripRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const actionsLayerRef = useRef<HTMLDivElement>(null);
  const pendingCloseFocusRef = useRef(false);
  const [draggingTabId, setDraggingTabId] = useState<string | null>(null);
  const [dropIndex, setDropIndex] = useState<number | null>(null);
  const [hoveredTabId, setHoveredTabId] = useState<string | null>(null);
  const [focusedTabId, setFocusedTabId] = useState<string | null>(null);
  const [menuOpenTabId, setMenuOpenTabId] = useState<string | null>(null);
  const newTabButtonId = `${paneId}-new-tab`;
  const mac = isMacPlatform();

  useLayoutEffect(() => {
    const content = contentRef.current;
    const layer = actionsLayerRef.current;
    if (!content || !layer) return;
    const tabIds = tabs.map((tab) => tab.id);
    const sync = () => {
      const contentRect = content.getBoundingClientRect();
      const items = new Map<string, HTMLElement>();
      content
        .querySelectorAll<HTMLElement>("[data-browser-tab-item]")
        .forEach((item) => {
          const id = item.dataset.browserTabItem;
          if (id) items.set(id, item);
        });
      const groups = new Map<string, HTMLElement>();
      layer
        .querySelectorAll<HTMLElement>("[data-browser-tab-actions]")
        .forEach((group) => {
          const id = group.dataset.browserTabActions;
          if (id) groups.set(id, group);
        });
      tabIds.forEach((id) => {
        const item = items.get(id);
        const group = groups.get(id);
        if (!item || !group) return;
        const itemRect = item.getBoundingClientRect();
        group.style.left = `${itemRect.left - contentRect.left}px`;
        group.style.top = `${itemRect.top - contentRect.top}px`;
        group.style.width = `${itemRect.width}px`;
        group.style.height = `${itemRect.height}px`;
      });
    };
    sync();
    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver(sync);
      observer.observe(content);
      content
        .querySelectorAll<HTMLElement>("[data-browser-tab-item]")
        .forEach((item) => observer?.observe(item));
    }
    window.addEventListener("resize", sync);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", sync);
    };
  }, [tabs]);

  useEffect(
    () =>
      subscribeBrowserTabDragEnd(() => {
        setDraggingTabId(null);
        setDropIndex(null);
      }),
    [],
  );

  useEffect(() => {
    if (!pendingCloseFocusRef.current) return;
    if (tabs.length === 0) {
      pendingCloseFocusRef.current = false;
      document.getElementById(newTabButtonId)?.focus({ preventScroll: true });
      return;
    }
    if (!selectedTabId) return;
    pendingCloseFocusRef.current = false;
    document
      .getElementById(tabDomId(paneId, selectedTabId))
      ?.focus({ preventScroll: true });
    revealTabInStrip(stripRef.current, selectedTabId);
  }, [newTabButtonId, paneId, selectedTabId, tabs.length]);

  useEffect(() => {
    if (!selectedTabId) return;
    revealTabInStrip(stripRef.current, selectedTabId);
  }, [selectedTabId]);

  const fire = (result: BrowserInstanceActionResult) => {
    if (result && typeof result.then === "function") {
      void Promise.resolve(result).catch(() => {});
    }
  };

  const activateThen = (action: () => void) => {
    if (!active) onActivate();
    action();
  };

  const slotAt = (clientX: number): number => {
    const strip = stripRef.current;
    if (!strip) return tabs.length;
    const items = strip.querySelectorAll<HTMLElement>(
      "[data-browser-tab-item]",
    );
    let slot = 0;
    for (const item of items) {
      const rect = item.getBoundingClientRect();
      if (clientX > rect.left + rect.width / 2) slot += 1;
      else break;
    }
    return slot;
  };

  const handleDragOver = (event: ReactDragEvent<HTMLDivElement>) => {
    if (activeBrowserTabDragSession(event.dataTransfer) === null) return;
    event.preventDefault();
    event.stopPropagation();
    event.dataTransfer.dropEffect = "move";
    setDropIndex(slotAt(event.clientX));
  };

  const handleDragLeave = (event: ReactDragEvent<HTMLDivElement>) => {
    const related = event.relatedTarget;
    if (related instanceof Node && event.currentTarget.contains(related)) {
      return;
    }
    setDropIndex(null);
  };

  const handleDrop = (event: ReactDragEvent<HTMLDivElement>) => {
    const payload = activeBrowserTabDragPayload(event.dataTransfer);
    if (payload === null) return;
    event.preventDefault();
    event.stopPropagation();
    const slot = slotAt(event.clientX);
    completeBrowserTabDrag();
    setDropIndex(null);
    if (payload.instanceId === instance.id) {
      const sourceIndex = tabs.findIndex((tab) => tab.id === payload.tabId);
      if (sourceIndex === -1) return;
      const finalIndex = sourceIndex < slot ? slot - 1 : slot;
      const clamped = Math.max(0, Math.min(tabs.length - 1, finalIndex));
      if (
        clamped !== sourceIndex &&
        !isNoOpMove(instance, payload.tabId, instance.id, clamped)
      ) {
        fire(actions.moveTab(payload.tabId, instance.id, clamped));
      }
      return;
    }
    const targetIndex = Math.max(0, Math.min(tabs.length, slot));
    fire(actions.moveTab(payload.tabId, instance.id, targetIndex));
  };

  const handleDragStart = (
    event: ReactDragEvent<HTMLButtonElement>,
    tab: BrowserTabInfo,
  ) => {
    event.stopPropagation();
    const title = tab.title || copy.tabs.untitled;
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData(
      BROWSER_TAB_DRAG_MIME,
      JSON.stringify({ instanceId: instance.id, tabId: tab.id }),
    );
    event.dataTransfer.setData("text/plain", title);
    setDraggingTabId(tab.id);
    if (!active) onActivate();
    beginBrowserTabDrag(
      { instanceId: instance.id, tabId: tab.id },
      {
        splitDropSelector,
        onMove: (targetInstanceId) => {
          if (targetInstanceId !== instance.id) {
            fire(actions.moveTab(tab.id, targetInstanceId));
          }
        },
        onSplit: () => fire(actions.splitTab(tab.id)),
      },
    );
  };

  const handleDragEnd = (event: ReactDragEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    setDraggingTabId(null);
    setDropIndex(null);
    endBrowserTabDrag();
  };

  const moveSelection = (
    event: ReactKeyboardEvent<HTMLButtonElement>,
    index: number,
    delta: number | "first" | "last",
  ) => {
    if (tabs.length === 0) return;
    let targetIndex: number;
    if (delta === "first") targetIndex = 0;
    else if (delta === "last") targetIndex = tabs.length - 1;
    else targetIndex = (index + delta + tabs.length) % tabs.length;
    const target = tabs[targetIndex];
    if (!target) return;
    event.preventDefault();
    event.stopPropagation();
    activateThen(() => {
      fire(actions.selectTab(target.id));
      document
        .getElementById(tabDomId(paneId, target.id))
        ?.focus({ preventScroll: true });
      revealTabInStrip(stripRef.current, target.id);
    });
  };

  const handleTabKeyDown = (
    event: ReactKeyboardEvent<HTMLButtonElement>,
    index: number,
    tab: BrowserTabInfo,
  ) => {
    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) {
      return;
    }
    switch (event.key) {
      case "ArrowLeft":
        moveSelection(event, index, -1);
        break;
      case "ArrowRight":
        moveSelection(event, index, 1);
        break;
      case "Home":
        moveSelection(event, index, "first");
        break;
      case "End":
        moveSelection(event, index, "last");
        break;
      case "Delete":
        event.preventDefault();
        event.stopPropagation();
        pendingCloseFocusRef.current = true;
        activateThen(() => fire(actions.closeTab(tab.id)));
        break;
    }
  };

  const activeState =
    state !== null &&
    state.instanceId === instance.id &&
    selectedTabId !== null &&
    state.tabId === selectedTabId
      ? state
      : null;
  const agentHarness =
    activeState?.agent && isHarnessId(activeState.agent)
      ? activeState.agent
      : null;

  const renderActions = (
    tab: BrowserTabInfo,
    index: number,
    visibleActions: boolean,
  ) => {
    const tabDetached =
      tab.id === selectedTabId && activeState?.detached === true;
    return (
      <div
        key={tab.id}
        data-browser-tab-actions={tab.id}
        onPointerEnter={() => setHoveredTabId(tab.id)}
        onPointerLeave={(event: ReactPointerEvent<HTMLDivElement>) => {
          if (relatedTabId(event.relatedTarget) === tab.id) return;
          setHoveredTabId((current) => (current === tab.id ? null : current));
        }}
        onFocus={() => setFocusedTabId(tab.id)}
        onBlur={(event: ReactFocusEvent<HTMLDivElement>) => {
          if (relatedTabId(event.relatedTarget) === tab.id) return;
          setFocusedTabId((current) => (current === tab.id ? null : current));
        }}
        className={cn(
          "absolute z-10 flex items-center justify-end gap-0 pr-0.5 transition-opacity",
          visibleActions ? "visible opacity-100" : "invisible opacity-0",
        )}
      >
        <TooltipIconButton
          label={copy.tabs.close(tab.title || copy.tabs.untitled)}
          aria-keyshortcuts="Delete"
          tabIndex={tab.id === selectedTabId ? 0 : -1}
          className="pointer-events-auto size-5 [&_svg]:size-3.5"
          onClick={(event) => {
            event.stopPropagation();
            pendingCloseFocusRef.current = true;
            activateThen(() => fire(actions.closeTab(tab.id)));
          }}
        >
          <XIcon />
        </TooltipIconButton>
        <DropdownMenu
          onOpenChange={(open) => {
            setMenuOpenTabId((current) => {
              if (open) return tab.id;
              return current === tab.id ? null : current;
            });
          }}
        >
          <DropdownMenuTrigger asChild>
            <TooltipIconButton
              label={copy.tabs.actions(tab.title || copy.tabs.untitled)}
              tabIndex={tab.id === selectedTabId ? 0 : -1}
              className="pointer-events-auto size-5 [&_svg]:size-3.5"
            >
              <DotsThreeIcon />
            </TooltipIconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="min-w-48">
            <DropdownMenuItem
              onSelect={() =>
                activateThen(() => fire(actions.selectTab(tab.id)))
              }
            >
              {copy.tabs.select}
            </DropdownMenuItem>
            <DropdownMenuItem
              disabled={index === 0}
              onSelect={() =>
                activateThen(() =>
                  fire(actions.moveTab(tab.id, instance.id, index - 1)),
                )
              }
            >
              {copy.tabs.moveLeft}
            </DropdownMenuItem>
            <DropdownMenuItem
              disabled={index === tabs.length - 1}
              onSelect={() =>
                activateThen(() =>
                  fire(actions.moveTab(tab.id, instance.id, index + 1)),
                )
              }
            >
              {copy.tabs.moveRight}
            </DropdownMenuItem>
            <DropdownMenuItem
              onSelect={() =>
                activateThen(() => fire(actions.duplicateTab(tab.id)))
              }
            >
              {copy.tabs.duplicate}
            </DropdownMenuItem>
            <DropdownMenuItem
              onSelect={() =>
                activateThen(() => fire(actions.splitTab(tab.id)))
              }
            >
              {copy.tabs.split}
            </DropdownMenuItem>
            {targets.some((target) => target.id !== instance.id) && (
              <DropdownMenuSub>
                <DropdownMenuSubTrigger>
                  {copy.tabs.moveTo}
                </DropdownMenuSubTrigger>
                <DropdownMenuSubContent>
                  {targets
                    .filter((target) => target.id !== instance.id)
                    .map((target) => (
                      <DropdownMenuItem
                        key={target.id}
                        onSelect={() =>
                          activateThen(() =>
                            fire(actions.moveTab(tab.id, target.id)),
                          )
                        }
                      >
                        {target.title}
                      </DropdownMenuItem>
                    ))}
                </DropdownMenuSubContent>
              </DropdownMenuSub>
            )}
            {tab.page !== null && (
              <DropdownMenuItem
                onSelect={() =>
                  activateThen(() =>
                    fire(
                      tabDetached
                        ? actions.attach(tab.page as number)
                        : actions.detach(tab.page as number),
                    ),
                  )
                }
              >
                {tabDetached ? copy.tabs.attach : copy.tabs.detach}
              </DropdownMenuItem>
            )}
            <DropdownMenuSeparator />
            <DropdownMenuItem
              variant="destructive"
              onSelect={() => {
                pendingCloseFocusRef.current = true;
                activateThen(() => fire(actions.closeTab(tab.id)));
              }}
            >
              {copy.tabs.closeAction}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    );
  };

  return (
    <div
      ref={stripRef}
      data-browser-tab-strip=""
      onDragEnter={handleDragOver}
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
      className="flex h-9 w-full min-w-0 shrink-0 items-center overflow-x-auto border-b border-hairline bg-sidebar [scrollbar-width:none]"
    >
      <div
        ref={contentRef}
        className="relative flex h-full min-w-max items-center gap-1 px-1.5"
      >
        <div
          role="tablist"
          aria-label={copy.tabs.label}
          className="flex h-full items-center gap-1"
        >
          {tabs.map((tab, index) => {
            const selected = tab.id === selectedTabId;
            const title = tab.title || copy.tabs.untitled;
            const selectedState = selected ? activeState : null;
            const tabPage = tab.page;
            const loading = selectedState?.loading === true;
            const restored = selectedState
              ? !selectedState.open || selectedState.page === null
              : tabPage === null;
            const detached = selectedState?.detached === true;
            const dropBefore = dropIndex === index && draggingTabId !== tab.id;
            const dropAfter =
              dropIndex === tabs.length &&
              index === tabs.length - 1 &&
              draggingTabId !== tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                role="tab"
                id={tabDomId(paneId, tab.id)}
                data-browser-tab-item={tab.id}
                aria-selected={selected}
                aria-controls={`${paneId}-panel`}
                aria-keyshortcuts="Delete"
                tabIndex={selected || (!selectedTabId && index === 0) ? 0 : -1}
                title={title}
                draggable
                onPointerEnter={() => setHoveredTabId(tab.id)}
                onPointerLeave={(
                  event: ReactPointerEvent<HTMLButtonElement>,
                ) => {
                  if (relatedTabId(event.relatedTarget) === tab.id) return;
                  setHoveredTabId((current) =>
                    current === tab.id ? null : current,
                  );
                }}
                onClick={() =>
                  activateThen(() => fire(actions.selectTab(tab.id)))
                }
                onKeyDown={(event) => handleTabKeyDown(event, index, tab)}
                onAuxClick={(event) => {
                  if (event.button !== 1) return;
                  event.preventDefault();
                  pendingCloseFocusRef.current = true;
                  activateThen(() => fire(actions.closeTab(tab.id)));
                }}
                onDragStart={(event) => handleDragStart(event, tab)}
                onDragEnd={handleDragEnd}
                className={cn(
                  "flex h-7 max-w-56 min-w-0 shrink-0 items-center gap-1.5 rounded-md border border-transparent py-0 pr-11 pl-2 text-ui outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50",
                  selected
                    ? "border-hairline bg-card text-foreground"
                    : "text-muted-foreground hover:bg-muted hover:text-foreground",
                  draggingTabId === tab.id && "opacity-50",
                  dropBefore && "shadow-[inset_2px_0_0_var(--agent)]",
                  dropAfter && "shadow-[inset_-2px_0_0_var(--agent)]",
                )}
              >
                {loading ? (
                  <SpinnerGapIcon
                    aria-hidden="true"
                    className="size-3 shrink-0 animate-spin text-live"
                  />
                ) : (
                  <span
                    aria-hidden="true"
                    className={cn(
                      "size-1.5 shrink-0 rounded-full",
                      restored ? "ring-1 ring-muted-foreground" : "bg-live",
                    )}
                  />
                )}
                <span className="min-w-0 flex-1 truncate">{title}</span>
                {tab.agentPage && (
                  <span className="flex shrink-0 items-center text-agent">
                    {selected && activeState?.agent ? (
                      <AgentBrandIcon
                        harness={agentHarness}
                        aria-hidden="true"
                        className="size-3"
                      />
                    ) : (
                      <SparkleIcon aria-hidden="true" className="size-3" />
                    )}
                    <span className="sr-only">{copy.tabs.agentTab}</span>
                  </span>
                )}
                <TabTeamMark tabId={tab.id} instanceId={instance.id} />
                {loading && (
                  <span className="sr-only">{copy.tabs.loading}</span>
                )}
                {!loading && restored && (
                  <span className="sr-only">{copy.tabs.restored}</span>
                )}
                {detached && (
                  <span className="sr-only">{copy.tabs.detached}</span>
                )}
              </button>
            );
          })}
        </div>
        <div
          ref={actionsLayerRef}
          className="pointer-events-none absolute inset-0"
        >
          {tabs.map((tab, index) => {
            const selected = tab.id === selectedTabId;
            const visibleActions =
              selected ||
              hoveredTabId === tab.id ||
              focusedTabId === tab.id ||
              menuOpenTabId === tab.id;
            return renderActions(tab, index, visibleActions);
          })}
        </div>
        <TooltipIconButton
          id={newTabButtonId}
          label={copy.tabs.newTab}
          shortcut={copy.shortcuts.newTab(mac)}
          aria-keyshortcuts="Control+T Meta+T"
          onClick={onNewTab}
          className="size-6 shrink-0"
        >
          <PlusIcon />
        </TooltipIconButton>
      </div>
    </div>
  );
}
