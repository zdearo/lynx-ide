import {
  BrowsersIcon,
  CornersInIcon,
  CornersOutIcon,
  SparkleIcon,
} from "@phosphor-icons/react";
import { memo, type PointerEvent as ReactPointerEvent } from "react";

import type { BrowserInstanceInfo } from "@/bindings";
import { ConnectedBrowserPane } from "@/browser/registry/ConnectedBrowserPane";
import { CaretUpIcon, MinusIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { cn } from "@/lib/utils";
import { teamBrowserCopy } from "@/ui-copy/team-browser";

export interface TeamBrowserNodeProps {
  instance: BrowserInstanceInfo;
  selected: boolean;
  minimized: boolean;
  focused: boolean;
  /** Whether the connected pane (and its surface) should be mounted. */
  renderPane: boolean;
  active: boolean;
  visible: boolean;
  onSelect: () => void;
  onToggleMinimized: () => void;
  onToggleFocus: () => void;
  onDragStart: (event: ReactPointerEvent<HTMLDivElement>) => void;
  onActivate?: () => void;
}

const text = teamBrowserCopy.teamBrowser;

function TeamBrowserNodeBase({
  instance,
  selected,
  minimized,
  focused,
  renderPane,
  active,
  visible,
  onSelect,
  onToggleMinimized,
  onToggleFocus,
  onDragStart,
  onActivate,
}: TeamBrowserNodeProps) {
  const selectedTab =
    instance.tabs.find(
      (tab) => tab.id === instance.selectedTabId || tab.selected,
    ) ?? instance.tabs[0];
  const title =
    instance.title.trim() || selectedTab?.title.trim() || text.untitled;
  const agentTab =
    instance.agentTabId !== null || selectedTab?.agentPage === true;

  return (
    <div
      role="group"
      aria-label={text.nodeLabel(title)}
      data-browser-node={instance.id}
      data-selected={selected ? "true" : undefined}
      tabIndex={0}
      onPointerDown={(event) => event.stopPropagation()}
      onClick={(event) => {
        event.stopPropagation();
        onSelect();
      }}
      onKeyDown={(event) => event.stopPropagation()}
      onKeyUp={(event) => event.stopPropagation()}
      onWheel={(event) => event.stopPropagation()}
      className={cn(
        "flex size-full min-h-0 flex-col overflow-hidden rounded-lg border bg-card text-ui text-card-foreground shadow-[0_3px_9px_rgb(0_0_0/0.2)]",
        selected
          ? "border-ring/60 ring-1 ring-ring/15"
          : "border-border hover:border-muted-foreground/50",
        focused && "shadow-[0_8px_24px_rgb(0_0_0/0.35)]",
      )}
    >
      <div
        data-browser-node-drag-handle=""
        onPointerDown={onDragStart}
        onDoubleClick={(event) => {
          if (
            event.target instanceof Element &&
            event.target.closest("button") !== null
          ) {
            return;
          }
          event.stopPropagation();
          onToggleFocus();
        }}
        className={cn(
          "flex h-8 shrink-0 cursor-grab items-center gap-1.5 border-b border-hairline bg-sidebar px-2 text-nested active:cursor-grabbing",
          minimized && "border-b-0",
        )}
      >
        <BrowsersIcon
          aria-hidden="true"
          weight="regular"
          className="size-3.5 shrink-0 text-muted-foreground"
        />
        <span className="min-w-0 flex-1 truncate font-medium">{title}</span>
        {agentTab && (
          <span className="flex shrink-0 items-center text-agent">
            <SparkleIcon
              aria-hidden="true"
              weight="regular"
              className="size-3"
            />
            <span className="sr-only">{text.agentTab}</span>
          </span>
        )}
        <TooltipIconButton
          label={minimized ? text.restore(title) : text.minimize(title)}
          className="size-6 shrink-0"
          onPointerDown={(event) => event.stopPropagation()}
          onClick={(event) => {
            event.stopPropagation();
            onToggleMinimized();
          }}
        >
          {minimized ? <CaretUpIcon /> : <MinusIcon />}
        </TooltipIconButton>
        <TooltipIconButton
          label={focused ? text.exitFocus : text.focus(title)}
          aria-pressed={focused}
          className="size-6 shrink-0"
          onPointerDown={(event) => event.stopPropagation()}
          onClick={(event) => {
            event.stopPropagation();
            onToggleFocus();
          }}
        >
          {focused ? <CornersInIcon /> : <CornersOutIcon />}
        </TooltipIconButton>
      </div>
      {!minimized &&
        (renderPane ? (
          <div
            className="flex min-h-0 min-w-0 flex-1 flex-col"
            onPointerDown={(event) => event.stopPropagation()}
          >
            <ConnectedBrowserPane
              instanceId={instance.id}
              active={active}
              visible={visible}
              onActivate={onActivate ?? onSelect}
              className="min-h-0 flex-1 rounded-b-lg"
            />
          </div>
        ) : (
          <div className="flex min-h-0 flex-1 items-center justify-center px-4 text-center text-meta text-muted-foreground">
            {text.hidden}
          </div>
        ))}
    </div>
  );
}

export const TeamBrowserNode = memo(TeamBrowserNodeBase);
