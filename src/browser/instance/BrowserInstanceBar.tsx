import type { RefObject } from "react";
import { useRef, useState } from "react";
import {
  ArrowSquareOutIcon,
  ArrowsClockwiseIcon,
  CheckIcon,
  CornersInIcon,
  HandGrabbingIcon,
  HandIcon,
  MagnifyingGlassIcon,
  MagnifyingGlassMinusIcon,
  MagnifyingGlassPlusIcon,
  MonitorIcon,
  SpeakerHighIcon,
  SpeakerSlashIcon,
  SparkleIcon,
  UsersThreeIcon,
} from "@phosphor-icons/react";

import type { BrowserInstanceInfo, BrowserTabState } from "@/bindings";
import {
  browserOwnerMember,
  browserSharedMembers,
  type BrowserShareMember,
} from "@/browser/registry/browser-sharing";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import {
  CaretRightIcon,
  DotsThreeIcon,
  XIcon,
} from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { isHarnessId } from "@/browser/browser-tabs";
import { cn } from "@/lib/utils";
import { isMacPlatform } from "@/platform-shortcuts";
import { browserInstanceCopy } from "@/ui-copy/browser-instance";

import { BrowserTabShareMenu } from "./BrowserTabShareMenu";
import {
  BROWSER_VIEWPORT_LIST,
  BROWSER_ZOOM_MAX,
  BROWSER_ZOOM_MIN,
  clampBrowserZoom,
  nextBrowserZoom,
  type BrowserInstanceActions,
  type BrowserInstanceActionResult,
  type BrowserViewportPreset,
} from "./browser-instance-actions";

type BrowserTabInfo = BrowserInstanceInfo["tabs"][number];

const copy = browserInstanceCopy.browserInstance;

function agentLabel(harness: string): string {
  const names: Readonly<Record<string, string>> = copy.agent.names;
  return Object.hasOwn(names, harness)
    ? names[harness]
    : copy.agent.names.unknown;
}

export interface BrowserInstanceBarProps {
  tab: BrowserTabInfo | null;
  state: BrowserTabState | null;
  active: boolean;
  viewportPreset: BrowserViewportPreset;
  addressInputRef: RefObject<HTMLInputElement | null>;
  actions: BrowserInstanceActions;
  onActivate: () => void;
  onViewportPreset: (preset: BrowserViewportPreset) => void;
  canAssignAgent?: boolean;
  profileId?: string;
  shareMembers?: readonly BrowserShareMember[];
  onFind?: () => void;
  onCloseTab?: () => void;
}

export function BrowserInstanceBar({
  tab,
  state,
  active,
  viewportPreset,
  addressInputRef,
  actions,
  onActivate,
  onViewportPreset,
  canAssignAgent = true,
  profileId = "default",
  shareMembers = [],
  onFind,
  onCloseTab,
}: BrowserInstanceBarProps) {
  const [typed, setTyped] = useState<string | null>(null);
  const composingRef = useRef(false);
  const matchingState =
    state !== null &&
    tab !== null &&
    state.instanceId === tab.instanceId &&
    state.tabId === tab.id
      ? state
      : null;
  const mac = isMacPlatform();
  const page = matchingState?.page ?? null;
  const canUsePage =
    page !== null &&
    matchingState !== null &&
    matchingState.open &&
    !matchingState.detached;
  const currentUrl = matchingState?.url ?? tab?.url ?? "";
  const loading = matchingState?.loading === true;
  const holder = matchingState?.holder ?? null;
  const agent = matchingState?.agent ?? null;
  const agentPage = matchingState?.agentPage ?? tab?.agentPage ?? false;
  const showAgent = agent !== null || agentPage;
  const agentHarness = agent && isHarnessId(agent) ? agent : null;
  const zoomPercent = clampBrowserZoom(matchingState?.zoomPercent ?? 100);
  const muted = matchingState?.muted === true;
  const ownerMember = browserOwnerMember(matchingState, shareMembers);
  const ownerHarnessValue = ownerMember?.harness ?? null;
  const ownerHarness =
    ownerHarnessValue !== null && isHarnessId(ownerHarnessValue)
      ? ownerHarnessValue
      : null;
  const sharedMembers = browserSharedMembers(matchingState, shareMembers);
  const sharedCount = matchingState?.sharedMemberIds.length ?? 0;
  const agentViewport = matchingState?.viewport ?? null;
  const canShare =
    tab !== null &&
    matchingState?.owner.kind === "workspace" &&
    actions.shareTab !== undefined &&
    actions.revokeTab !== undefined;

  const fire = (result: BrowserInstanceActionResult | undefined) => {
    if (result && typeof result.then === "function") {
      void Promise.resolve(result).catch(() => {});
    }
  };

  const activateThen = (action: () => void) => {
    if (!active) onActivate();
    action();
  };

  const submitAddress = () => {
    if (page === null || !canUsePage) return;
    const value = (typed ?? currentUrl).trim();
    if (value === "") return;
    activateThen(() => fire(actions.navigate(page, value)));
    setTyped(null);
  };

  return (
    <div
      role="toolbar"
      aria-label={copy.bar.label}
      data-browser-profile={profileId}
      className="flex h-9 shrink-0 items-center gap-0.5 border-b border-hairline bg-sidebar px-1.5"
    >
      <TooltipIconButton
        label={copy.bar.back}
        shortcut={copy.shortcuts.back(mac)}
        aria-keyshortcuts="Alt+ArrowLeft Meta+["
        disabled={!canUsePage || !matchingState?.canGoBack}
        onClick={() => {
          if (page !== null) {
            activateThen(() => fire(actions.goBack(page)));
          }
        }}
      >
        <CaretRightIcon className="rotate-180" />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.bar.forward}
        shortcut={copy.shortcuts.forward(mac)}
        aria-keyshortcuts="Alt+ArrowRight Meta+]"
        disabled={!canUsePage || !matchingState?.canGoForward}
        onClick={() => {
          if (page !== null) {
            activateThen(() => fire(actions.goForward(page)));
          }
        }}
      >
        <CaretRightIcon />
      </TooltipIconButton>
      {loading ? (
        <TooltipIconButton
          label={copy.bar.stop}
          disabled={!canUsePage}
          onClick={() => {
            if (page !== null) {
              activateThen(() => fire(actions.stop(page)));
            }
          }}
        >
          <XIcon />
        </TooltipIconButton>
      ) : (
        <TooltipIconButton
          label={copy.bar.reload}
          shortcut={`${copy.shortcuts.reload(mac)} / ${copy.shortcuts.hardReload(mac)}`}
          aria-keyshortcuts="Control+R Meta+R Control+Shift+R Meta+Shift+R"
          aria-description={copy.bar.reloadShift}
          disabled={!canUsePage}
          onClick={(event) => {
            if (page !== null) {
              activateThen(() => fire(actions.reload(page, event.shiftKey)));
            }
          }}
        >
          <ArrowsClockwiseIcon />
        </TooltipIconButton>
      )}
      <form
        className="min-w-0 flex-1"
        onSubmit={(event) => {
          event.preventDefault();
          if (composingRef.current) return;
          submitAddress();
        }}
      >
        <Input
          ref={addressInputRef}
          aria-label={copy.bar.address}
          aria-keyshortcuts="Control+L Meta+L"
          placeholder={copy.bar.addressPlaceholder}
          disabled={!canUsePage}
          className="h-[30px] rounded-md border-hairline bg-background font-mono text-nested shadow-none"
          value={typed ?? currentUrl}
          onChange={(event) => setTyped(event.target.value)}
          onCompositionStart={() => {
            composingRef.current = true;
          }}
          onCompositionEnd={() => {
            composingRef.current = false;
          }}
          onBlur={() => {
            composingRef.current = false;
            setTyped(null);
          }}
          onFocus={(event) => event.target.select()}
          onKeyDown={(event) => {
            if (
              event.nativeEvent.isComposing ||
              event.nativeEvent.keyCode === 229
            ) {
              return;
            }
            if (event.key !== "Escape") return;
            event.preventDefault();
            event.stopPropagation();
            setTyped(null);
            event.currentTarget.blur();
          }}
          spellCheck={false}
          autoComplete="off"
        />
      </form>
      {profileId !== "default" && (
        <span
          data-browser-profile-label={profileId}
          title={copy.profile(profileId)}
          className="flex h-6 max-w-24 min-w-0 shrink items-center rounded-md bg-muted px-1.5 font-mono text-meta text-muted-foreground"
        >
          <span className="min-w-0 truncate">{copy.profile(profileId)}</span>
        </span>
      )}
      {ownerMember !== null && (
        <span
          data-browser-owner-member={ownerMember.id}
          aria-label={copy.sharing.ownedBy(ownerMember.role)}
          title={copy.sharing.ownedBy(ownerMember.role)}
          className="flex h-6 max-w-28 min-w-0 shrink items-center gap-1.5 rounded-md bg-agent/15 px-2 text-meta text-foreground"
        >
          {ownerHarness !== null ? (
            <AgentBrandIcon
              harness={ownerHarness}
              aria-hidden="true"
              className="size-3 shrink-0"
            />
          ) : (
            <UsersThreeIcon aria-hidden="true" className="size-3 shrink-0" />
          )}
          <span className="min-w-0 truncate">{ownerMember.role}</span>
        </span>
      )}
      {sharedCount > 0 && (
        <span
          data-browser-shared-members={sharedMembers
            .map((member) => member.id)
            .join(",")}
          aria-label={copy.sharing.sharedWithRoles(
            sharedMembers.map((member) => member.role).join(", "),
          )}
          title={sharedMembers.map((member) => member.role).join(", ")}
          className="flex h-6 shrink-0 items-center gap-1 rounded-md bg-muted px-1.5 text-meta text-muted-foreground"
        >
          <UsersThreeIcon aria-hidden="true" className="size-3" />
          <span className="tabular-nums">{sharedCount}</span>
        </span>
      )}
      {showAgent && (
        <span
          title={
            agent ? copy.agent.working(agentLabel(agent)) : copy.agent.assigned
          }
          className="flex h-6 max-w-36 min-w-0 shrink items-center gap-1.5 rounded-md bg-agent/15 px-2 text-meta text-foreground"
        >
          <AgentBrandIcon
            harness={agentHarness}
            aria-hidden="true"
            className="size-3 shrink-0"
          />
          <span className="min-w-0 truncate">
            {agent
              ? copy.agent.working(agentLabel(agent))
              : copy.agent.assigned}
          </span>
        </span>
      )}
      {canAssignAgent && actions.assignAgent && page !== null && (
        <TooltipIconButton
          label={agentPage ? copy.agent.assignedLabel : copy.agent.assign}
          aria-pressed={agentPage}
          disabled={!canUsePage}
          className={cn(agentPage && "text-agent")}
          onClick={() => {
            activateThen(() => {
              if (page !== null) fire(actions.assignAgent?.(page));
            });
          }}
        >
          <SparkleIcon />
        </TooltipIconButton>
      )}
      {(showAgent || holder === "person") && page !== null && (
        <>
          <span aria-live="polite" className="sr-only">
            {holder === "person" ? copy.agent.inHand : ""}
          </span>
          <TooltipIconButton
            label={
              holder === "person" ? copy.agent.giveBack : copy.agent.takeOver
            }
            aria-pressed={holder === "person"}
            disabled={!canUsePage}
            className={cn(holder === "person" && "bg-accent text-foreground")}
            onClick={() => {
              activateThen(() =>
                fire(
                  holder === "person"
                    ? actions.giveBack(page)
                    : actions.takeControl(page),
                ),
              );
            }}
          >
            {holder === "person" ? <HandGrabbingIcon /> : <HandIcon />}
          </TooltipIconButton>
        </>
      )}
      {canShare && tab !== null && matchingState !== null && (
        <BrowserTabShareMenu
          tab={tab}
          owner={matchingState.owner}
          state={matchingState}
          members={shareMembers}
          actions={actions}
          onActivate={onActivate}
        />
      )}
      {matchingState?.detached ? (
        <TooltipIconButton
          label={copy.bar.attach}
          disabled={page === null}
          onClick={() => {
            if (page !== null) {
              activateThen(() => fire(actions.attach(page)));
            }
          }}
        >
          <CornersInIcon />
        </TooltipIconButton>
      ) : (
        <TooltipIconButton
          label={copy.bar.detach}
          disabled={!canUsePage}
          onClick={() => {
            if (page !== null) {
              activateThen(() => fire(actions.detach(page)));
            }
          }}
        >
          <ArrowSquareOutIcon />
        </TooltipIconButton>
      )}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <TooltipIconButton
            label={copy.viewport.label}
            data-browser-viewport-override={
              agentViewport !== null ? "true" : undefined
            }
            className={cn(agentViewport !== null && "text-agent")}
          >
            <MonitorIcon />
          </TooltipIconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="min-w-48">
          {agentViewport !== null && (
            <>
              <DropdownMenuLabel className="tabular-nums">
                {copy.viewport.agent(
                  agentViewport.width,
                  agentViewport.height,
                  agentViewport.deviceScaleFactor ?? 1,
                )}
              </DropdownMenuLabel>
              <DropdownMenuItem
                disabled={!canUsePage || actions.clearViewport === undefined}
                onSelect={() => {
                  if (page === null || !canUsePage) return;
                  activateThen(() => fire(actions.clearViewport?.(page)));
                }}
              >
                {copy.viewport.followCanvas}
                <span className="sr-only">{copy.viewport.clearAgent}</span>
              </DropdownMenuItem>
              <DropdownMenuSeparator />
            </>
          )}
          {BROWSER_VIEWPORT_LIST.map((preset) => (
            <DropdownMenuItem
              key={preset}
              onSelect={() => onViewportPreset(preset)}
            >
              <span className="grid size-4 shrink-0 place-items-center">
                {viewportPreset === preset && (
                  <CheckIcon aria-hidden="true" className="size-3.5" />
                )}
              </span>
              {copy.viewport.options[preset]}
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
      {agentViewport !== null && (
        <span
          role="status"
          data-browser-viewport=""
          title={copy.viewport.agent(
            agentViewport.width,
            agentViewport.height,
            agentViewport.deviceScaleFactor ?? 1,
          )}
          className="flex h-6 shrink-0 items-center rounded-md bg-agent/15 px-1.5 font-mono text-meta text-foreground tabular-nums"
        >
          {copy.viewport.agentCompact(
            agentViewport.width,
            agentViewport.height,
            agentViewport.deviceScaleFactor ?? 1,
          )}
        </span>
      )}
      {canUsePage && muted && (
        <span
          role="status"
          aria-label={copy.bar.muted}
          title={copy.bar.muted}
          data-browser-muted=""
          className="flex size-6 shrink-0 items-center justify-center text-muted-foreground"
        >
          <SpeakerSlashIcon
            aria-hidden="true"
            weight="regular"
            className="size-3.5"
          />
        </span>
      )}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <TooltipIconButton label={copy.bar.more} disabled={!canUsePage}>
            <DotsThreeIcon />
          </TooltipIconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="min-w-52">
          {onFind && (
            <DropdownMenuItem
              disabled={!canUsePage}
              aria-keyshortcuts="Control+F Meta+F"
              onSelect={() => activateThen(() => onFind())}
            >
              <MagnifyingGlassIcon aria-hidden="true" />
              {copy.bar.find}
              <DropdownMenuShortcut>
                {copy.shortcuts.find(mac)}
              </DropdownMenuShortcut>
            </DropdownMenuItem>
          )}
          <DropdownMenuSeparator />
          <DropdownMenuLabel className="tabular-nums">
            {copy.bar.zoomLevel(zoomPercent)}
          </DropdownMenuLabel>
          <DropdownMenuItem
            disabled={!canUsePage || zoomPercent <= BROWSER_ZOOM_MIN}
            aria-keyshortcuts="Meta+- Control+-"
            onSelect={() => {
              if (page === null || !canUsePage) return;
              activateThen(() =>
                fire(actions.setZoom(page, nextBrowserZoom(zoomPercent, -1))),
              );
            }}
          >
            <MagnifyingGlassMinusIcon aria-hidden="true" />
            {copy.bar.zoomOut}
            <DropdownMenuShortcut>
              {copy.shortcuts.zoomOut(mac)}
            </DropdownMenuShortcut>
          </DropdownMenuItem>
          <DropdownMenuItem
            disabled={!canUsePage || zoomPercent >= BROWSER_ZOOM_MAX}
            aria-keyshortcuts="Meta+= Control+="
            onSelect={() => {
              if (page === null || !canUsePage) return;
              activateThen(() =>
                fire(actions.setZoom(page, nextBrowserZoom(zoomPercent, 1))),
              );
            }}
          >
            <MagnifyingGlassPlusIcon aria-hidden="true" />
            {copy.bar.zoomIn}
            <DropdownMenuShortcut>
              {copy.shortcuts.zoomIn(mac)}
            </DropdownMenuShortcut>
          </DropdownMenuItem>
          <DropdownMenuItem
            disabled={!canUsePage || zoomPercent === 100}
            aria-keyshortcuts="Meta+0 Control+0"
            onSelect={() => {
              if (page === null || !canUsePage) return;
              activateThen(() => fire(actions.setZoom(page, 100)));
            }}
          >
            <MagnifyingGlassIcon aria-hidden="true" />
            {copy.bar.zoomReset}
            <DropdownMenuShortcut>
              {copy.shortcuts.zoomReset(mac)}
            </DropdownMenuShortcut>
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuCheckboxItem
            checked={muted}
            disabled={!canUsePage}
            onCheckedChange={(checked) => {
              if (page === null || !canUsePage) return;
              activateThen(() =>
                fire(actions.setMuted(page, checked === true)),
              );
            }}
          >
            {muted ? (
              <SpeakerHighIcon aria-hidden="true" />
            ) : (
              <SpeakerSlashIcon aria-hidden="true" />
            )}
            {muted ? copy.bar.unmute : copy.bar.mute}
          </DropdownMenuCheckboxItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem
            disabled={!canUsePage}
            onSelect={() => {
              if (page !== null) {
                activateThen(() => fire(actions.reload(page, false)));
              }
            }}
          >
            {copy.bar.reload}
            <DropdownMenuShortcut>
              {copy.shortcuts.reload(mac)}
            </DropdownMenuShortcut>
          </DropdownMenuItem>
          <DropdownMenuItem
            disabled={!canUsePage}
            onSelect={() => {
              if (page !== null) {
                activateThen(() => fire(actions.reload(page, true)));
              }
            }}
          >
            {copy.bar.hardReload}
            <DropdownMenuShortcut>
              {copy.shortcuts.hardReload(mac)}
            </DropdownMenuShortcut>
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      {onCloseTab && (
        <TooltipIconButton
          label={copy.tabs.close(tab?.title || copy.tabs.untitled)}
          shortcut={copy.shortcuts.closeTab(mac)}
          aria-keyshortcuts="Control+W Meta+W"
          className="shrink-0"
          onClick={onCloseTab}
        >
          <XIcon />
        </TooltipIconButton>
      )}
    </div>
  );
}
