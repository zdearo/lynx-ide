import {
  BrowsersIcon,
  HandGrabbingIcon,
  MonitorIcon,
  SparkleIcon,
  UsersThreeIcon,
} from "@phosphor-icons/react";
import {
  memo,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";

import type { BrowserInstanceInfo, BrowserTabInfo } from "@/bindings";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import { ConnectedBrowserPane } from "@/browser/registry/ConnectedBrowserPane";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TeamMediaCard } from "@/team/TeamMediaCard";
import type { TeamMember } from "@/team/team-fixtures";
import { copy as appCopy } from "@/ui-copy";
import { browserInstanceCopy } from "@/ui-copy/browser-instance";
import { teamBrowserCopy } from "@/ui-copy/team-browser";

export interface TeamBrowserNodeProps {
  instance: BrowserInstanceInfo;
  tab: BrowserTabInfo;
  /** The team member whose session owns this tab, when it still exists. */
  ownerMember?: TeamMember | null;
  /** The members this tab is shared with right now. */
  sharedMembers?: readonly TeamMember[];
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
  tab,
  ownerMember = null,
  sharedMembers = [],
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
  const title = tab.title.trim() || instance.title.trim() || text.untitled;
  const state = useBrowserRegistry((current) => {
    const candidate = current.states[tab.id];
    return candidate !== undefined &&
      candidate.tabId === tab.id &&
      candidate.instanceId === instance.id
      ? candidate
      : null;
  });
  const page = state?.page ?? null;
  const agentAction = useBrowserRegistry((current) =>
    page === null ? null : (current.agentActions[page] ?? null),
  );
  const holder = state?.holder ?? null;
  const agentTab =
    instance.agentTabId === tab.id ||
    tab.agentPage ||
    state?.agentPage === true;

  const extras: ReactNode = (
    <>
      {minimized && state?.viewport != null && (
        <span
          data-browser-node-viewport-chip=""
          title={browserInstanceCopy.browserInstance.viewport.agent(
            state.viewport.width,
            state.viewport.height,
            state.viewport.deviceScaleFactor ?? 1,
          )}
          className="flex shrink-0 items-center gap-1 rounded-sm bg-agent/15 px-1.5 py-px font-mono text-meta text-foreground tabular-nums"
        >
          <MonitorIcon aria-hidden="true" className="size-3" />
          {browserInstanceCopy.browserInstance.viewport.agentCompact(
            state.viewport.width,
            state.viewport.height,
            state.viewport.deviceScaleFactor ?? 1,
          )}
        </span>
      )}
      {instance.profileId !== "default" && (
        <span
          data-browser-node-profile={instance.profileId}
          title={browserInstanceCopy.browserInstance.profile(
            instance.profileId,
          )}
          className="flex max-w-24 shrink-0 items-center rounded-sm bg-muted px-1.5 py-px font-mono text-meta text-muted-foreground"
        >
          <span className="min-w-0 truncate">
            {browserInstanceCopy.browserInstance.profile(instance.profileId)}
          </span>
        </span>
      )}
      {ownerMember !== null && (
        <span
          data-browser-node-owner={ownerMember.id}
          aria-label={text.ownedBy(ownerMember.role)}
          title={text.ownedBy(ownerMember.role)}
          className="flex max-w-24 shrink-0 items-center gap-1 rounded-sm bg-agent/15 px-1.5 py-px text-meta text-foreground"
        >
          {ownerMember.kind === "agent" && ownerMember.harness !== null ? (
            <AgentBrandIcon
              harness={ownerMember.harness}
              aria-hidden="true"
              className="size-3 shrink-0"
            />
          ) : (
            <UsersThreeIcon aria-hidden="true" className="size-3 shrink-0" />
          )}
          <span className="min-w-0 truncate">{ownerMember.role}</span>
        </span>
      )}
      {sharedMembers.length > 0 && (
        <span
          data-browser-node-shared={sharedMembers
            .map((member) => member.id)
            .join(",")}
          aria-label={text.sharedWith(
            sharedMembers.map((member) => member.role).join(", "),
          )}
          title={text.sharedWith(
            sharedMembers.map((member) => member.role).join(", "),
          )}
          className="flex shrink-0 items-center gap-1"
        >
          {sharedMembers.slice(0, 2).map((member) => (
            <span
              key={member.id}
              data-browser-node-shared-member={member.id}
              className="flex max-w-20 items-center gap-1 rounded-sm bg-muted px-1.5 py-px text-meta text-muted-foreground"
            >
              <UsersThreeIcon aria-hidden="true" className="size-3 shrink-0" />
              <span className="min-w-0 truncate">{member.role}</span>
            </span>
          ))}
          {sharedMembers.length > 2 && (
            <span className="rounded-sm bg-muted px-1.5 py-px text-meta text-muted-foreground tabular-nums">
              +{sharedMembers.length - 2}
            </span>
          )}
        </span>
      )}
      {holder === "person" ? (
        <span
          role="status"
          data-browser-node-control="person"
          title={appCopy.browser.control.inHand}
          className="flex max-w-28 shrink-0 items-center gap-1 text-meta text-foreground"
        >
          <HandGrabbingIcon aria-hidden="true" className="size-3" />
          <span className="truncate">
            {appCopy.browser.control.inHandShort}
          </span>
        </span>
      ) : (
        agentAction !== null && (
          <span
            role="status"
            data-browser-node-activity={agentAction.agent}
            title={`${appCopy.browser.inControl(agentAction.agent)} · ${agentAction.summary}`}
            className="flex max-w-28 shrink-0 items-center gap-1 text-meta text-muted-foreground"
          >
            <span
              aria-hidden="true"
              className="size-1.5 shrink-0 animate-pulse rounded-full bg-live motion-reduce:animate-none"
            />
            <span className="truncate">{agentAction.summary}</span>
          </span>
        )
      )}
      {agentTab && (
        <span className="flex shrink-0 items-center text-agent">
          <SparkleIcon aria-hidden="true" weight="regular" className="size-3" />
          <span className="sr-only">{text.agentTab}</span>
        </span>
      )}
    </>
  );

  return (
    <TeamMediaCard
      ariaLabel={text.nodeLabel(title)}
      title={title}
      icon={
        <BrowsersIcon
          aria-hidden="true"
          weight="regular"
          className="size-3.5 shrink-0 text-muted-foreground"
        />
      }
      extras={extras}
      selected={selected}
      minimized={minimized}
      focused={focused}
      minimizeLabel={text.minimize(title)}
      restoreLabel={text.restore(title)}
      focusLabel={text.focus(title)}
      exitFocusLabel={text.exitFocus}
      rootData={{
        "data-browser-node": tab.id,
        "data-browser-instance": instance.id,
        "data-browser-tab": tab.id,
        "data-browser-node-profile": instance.profileId,
        "data-browser-node-viewport":
          state?.viewport != null
            ? `${state.viewport.width}x${state.viewport.height}@${state.viewport.deviceScaleFactor ?? 1}`
            : undefined,
      }}
      dragHandleData={{ "data-browser-node-drag-handle": "" }}
      onSelect={onSelect}
      onToggleMinimized={onToggleMinimized}
      onToggleFocus={onToggleFocus}
      onDragStart={onDragStart}
    >
      {renderPane ? (
        <div
          className="flex min-h-0 min-w-0 flex-1 flex-col"
          onPointerDown={(event) => event.stopPropagation()}
        >
          <ConnectedBrowserPane
            instanceId={instance.id}
            tabId={tab.id}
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
      )}
    </TeamMediaCard>
  );
}

export const TeamBrowserNode = memo(TeamBrowserNodeBase);
