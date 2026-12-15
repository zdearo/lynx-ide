import {
  ArrowCounterClockwiseIcon,
  CheckIcon,
  ClockCounterClockwiseIcon,
  CopyIcon,
  CrosshairIcon,
  GlobeSimpleIcon,
  PencilSimpleIcon,
  SpinnerGapIcon,
  TrashIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";

import type { BrowserInstanceInfo } from "@/bindings";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { DotsThreeIcon } from "@/components/icons/line-icons";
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
import { agentName, isHarnessId } from "@/browser/browser-tabs";
import { useBrowserStore } from "@/browser/browser-store";
import { cn } from "@/lib/utils";
import { browserHubCopy } from "@/ui-copy/browser-hub";

import {
  DEFAULT_BROWSER_PROFILE_ID,
  TEMPORARY_BROWSER_PROFILE_ID,
  displayHost,
  displayTitle,
  displayUrl,
  type BrowserCardStatus,
  type BrowserHubCardInfo,
} from "./browser-hub-model";

const copy = browserHubCopy.browserHub;

function statusText(status: BrowserCardStatus): string {
  switch (status.kind) {
    case "loading":
      return copy.card.status.loading;
    case "error":
      return copy.card.status.error;
    case "working":
      return copy.card.status.working(agentName(status.agent ?? ""));
    case "open":
      return copy.card.status.open;
    case "detached":
      return copy.card.status.detached;
    case "saved":
      return copy.card.status.saved;
  }
}

function StatusMark({ status }: { status: BrowserCardStatus }) {
  switch (status.kind) {
    case "loading":
      return (
        <SpinnerGapIcon
          aria-hidden="true"
          className="size-3 shrink-0 animate-spin text-live"
        />
      );
    case "error":
      return (
        <WarningCircleIcon
          aria-hidden="true"
          className="size-3 shrink-0 text-destructive"
        />
      );
    case "working":
      return (
        <span
          aria-hidden="true"
          className="size-1.5 shrink-0 animate-pulse rounded-full bg-agent motion-reduce:animate-none"
        />
      );
    case "open":
      return (
        <span
          aria-hidden="true"
          className="size-1.5 shrink-0 rounded-full bg-live"
        />
      );
    case "detached":
    case "saved":
      return (
        <span
          aria-hidden="true"
          className="size-1.5 shrink-0 rounded-full ring-1 ring-muted-foreground"
        />
      );
  }
}

export interface BrowserCardProps {
  card: BrowserHubCardInfo;
  onOpen: (instance: BrowserInstanceInfo, tabId?: string | null) => void;
  onReveal: (instance: BrowserInstanceInfo, tabId?: string | null) => void;
  onReopen: (instance: BrowserInstanceInfo) => void;
  onHistory: (instance: BrowserInstanceInfo) => void;
  onRename: (instance: BrowserInstanceInfo) => void;
  onDuplicate: (instance: BrowserInstanceInfo) => void;
  onClose: (instance: BrowserInstanceInfo) => void;
}

export function BrowserCard({
  card,
  onOpen,
  onReveal,
  onReopen,
  onHistory,
  onRename,
  onDuplicate,
  onClose,
}: BrowserCardProps) {
  const {
    instance,
    selectedTab,
    selectedState,
    selectedTabTitle,
    selectedUrl,
    status,
    owner,
    tabs,
    directTabId,
  } = card;
  const title = displayTitle(instance.title) || copy.card.untitled;
  const url = displayUrl(selectedUrl);
  const host = displayHost(selectedUrl);
  const tabCount = instance.tabs.length;
  const livePage =
    selectedState !== null ? selectedState.page : (selectedTab?.page ?? null);
  const allowThumbnail =
    owner.kind !== "personal" &&
    instance.profileId !== TEMPORARY_BROWSER_PROFILE_ID &&
    livePage !== null;
  const thumbnail = useBrowserStore((state) =>
    allowThumbnail && livePage !== null
      ? state.thumbnails[livePage]
      : undefined,
  );
  const thumbnailUrl =
    thumbnail !== undefined && thumbnail !== ""
      ? `data:image/png;base64,${thumbnail}`
      : null;
  const harness =
    status.agent !== null && isHarnessId(status.agent) ? status.agent : null;
  const showAgentTab = status.kind !== "working" && status.agentPage;
  const sharedCount = selectedState?.sharedMemberIds.length ?? 0;
  const workerOwned = selectedState?.ownerSessionId != null;
  const profileLabel =
    instance.profileId !== DEFAULT_BROWSER_PROFILE_ID
      ? copy.card.profile(instance.profileId)
      : null;
  const revealTabId = directTabId ?? selectedTab?.id ?? null;

  return (
    <li className="min-w-0">
      <article className="group/card relative min-w-0 overflow-hidden rounded-lg border border-hairline bg-card transition-colors hover:border-border focus-within:border-border">
        <button
          type="button"
          aria-label={copy.card.open(title)}
          onClick={() => onOpen(instance, directTabId)}
          className="block w-full min-w-0 rounded-lg p-2.5 text-left outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
        >
          <div
            aria-hidden="true"
            className="flex aspect-[16/10] w-full min-w-0 flex-col overflow-hidden rounded-md border border-border bg-muted/25"
          >
            <div className="flex h-6 shrink-0 items-center gap-1.5 border-b border-hairline bg-sidebar/60 px-2">
              <GlobeSimpleIcon className="size-3 shrink-0 text-muted-foreground" />
              <span className="min-w-0 flex-1 truncate font-mono text-meta text-muted-foreground">
                {host || copy.card.noAddress}
              </span>
              <span className="shrink-0 rounded-sm bg-muted px-1.5 py-px text-meta text-muted-foreground tabular-nums">
                {copy.card.tabs(tabCount)}
              </span>
            </div>
            {thumbnailUrl !== null ? (
              <div className="relative min-h-0 flex-1 overflow-hidden bg-muted">
                <img
                  src={thumbnailUrl}
                  alt=""
                  className="size-full object-cover object-top"
                />
              </div>
            ) : (
              <div className="flex min-h-0 flex-1 flex-col justify-center gap-1 overflow-hidden bg-muted/25 px-2.5 py-2">
                <p className="line-clamp-2 text-nested font-medium text-foreground">
                  {selectedTabTitle}
                </p>
                <p className="truncate font-mono text-meta text-muted-foreground">
                  {url || copy.card.noAddress}
                </p>
              </div>
            )}
          </div>

          <div className="mt-2.5 flex min-w-0 items-start gap-2">
            <div className="min-w-0 flex-1">
              <h3 className="truncate text-ui font-semibold text-foreground">
                {title}
              </h3>
              <div className="mt-0.5 flex min-w-0 flex-wrap items-center gap-1.5">
                <p className="min-w-0 truncate text-meta text-muted-foreground">
                  {owner.ownerLabel}
                </p>
                {profileLabel !== null && (
                  <span className="inline-flex max-w-full min-w-0 rounded-sm bg-muted px-1.5 py-px font-mono text-meta text-muted-foreground">
                    <span className="truncate">{profileLabel}</span>
                  </span>
                )}
              </div>
            </div>
          </div>

          <div className="mt-2 flex min-w-0 flex-wrap items-center gap-1.5 text-meta">
            <span className="flex min-w-0 items-center gap-1.5 text-muted-foreground">
              <StatusMark status={status} />
              <span className="truncate">{statusText(status)}</span>
            </span>
            {showAgentTab && (
              <span className="inline-flex max-w-full min-w-0 items-center gap-1 rounded-sm bg-agent/15 px-1.5 py-px text-meta text-foreground">
                <AgentBrandIcon
                  harness={harness}
                  aria-hidden="true"
                  className="size-3 shrink-0"
                />
                <span className="min-w-0 truncate">{copy.card.agentTab}</span>
              </span>
            )}
            {workerOwned && (
              <span className="inline-flex min-w-0 items-center rounded-sm bg-muted px-1.5 py-px text-meta">
                <span className="truncate">{copy.card.workerOwned}</span>
              </span>
            )}
            {sharedCount > 0 && (
              <span className="inline-flex min-w-0 items-center rounded-sm bg-muted px-1.5 py-px text-meta">
                <span className="truncate">
                  {copy.card.shared(sharedCount)}
                </span>
              </span>
            )}
            {status.holderPerson && (
              <span className="inline-flex min-w-0 items-center rounded-sm bg-muted px-1.5 py-px text-meta text-foreground">
                <span className="truncate">
                  {copy.card.status.personControl}
                </span>
              </span>
            )}
          </div>
        </button>

        <div className="absolute top-3.5 right-3.5 z-10">
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <TooltipIconButton
                label={copy.card.actions(title)}
                className={cn(
                  "size-6 border border-hairline bg-card/90 text-muted-foreground backdrop-blur-sm transition-opacity hover:text-foreground",
                  "opacity-0 group-focus-within/card:opacity-100 group-hover/card:opacity-100 data-[state=open]:opacity-100",
                )}
              >
                <DotsThreeIcon />
              </TooltipIconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="min-w-48">
              <DropdownMenuItem onSelect={() => onOpen(instance, directTabId)}>
                {copy.card.menu.openHere}
              </DropdownMenuItem>
              {tabs.length > 0 && (
                <DropdownMenuSub>
                  <DropdownMenuSubTrigger>
                    {copy.card.menu.tabs}
                  </DropdownMenuSubTrigger>
                  <DropdownMenuSubContent className="max-h-80 min-w-64 max-w-[min(22rem,calc(100vw-2rem))] overflow-y-auto">
                    {tabs.map((tab) => (
                      <DropdownMenuItem
                        key={tab.id}
                        title={
                          tab.host ? `${tab.title} · ${tab.host}` : tab.title
                        }
                        className="min-w-0"
                        onSelect={() => onOpen(instance, tab.id)}
                      >
                        <div className="grid min-w-0 flex-1 gap-0.5">
                          <div className="flex min-w-0 items-center gap-1.5">
                            {tab.selected && (
                              <CheckIcon
                                aria-hidden="true"
                                className="size-3 shrink-0 text-muted-foreground"
                              />
                            )}
                            <span className="min-w-0 truncate text-ui">
                              {tab.title}
                            </span>
                          </div>
                          <div className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5 text-meta text-muted-foreground">
                            <span className="min-w-0 max-w-full truncate font-mono">
                              {tab.host || copy.card.noAddress}
                            </span>
                            {tab.agentPage && (
                              <span className="shrink-0 rounded-sm bg-agent/15 px-1 py-px text-meta text-foreground">
                                {copy.card.agentTab}
                              </span>
                            )}
                            {tab.workerOwned && (
                              <span className="shrink-0 rounded-sm bg-muted px-1 py-px text-meta">
                                {copy.card.workerOwned}
                              </span>
                            )}
                            {tab.sharedCount > 0 && (
                              <span className="shrink-0 rounded-sm bg-muted px-1 py-px text-meta">
                                {copy.card.shared(tab.sharedCount)}
                              </span>
                            )}
                            {tab.detached && (
                              <span className="shrink-0">
                                {copy.card.status.detached}
                              </span>
                            )}
                            {tab.restored && (
                              <span className="shrink-0">
                                {copy.card.tabRestored}
                              </span>
                            )}
                          </div>
                        </div>
                        {tab.selected && (
                          <span className="sr-only">
                            {copy.card.tabSelected}
                          </span>
                        )}
                      </DropdownMenuItem>
                    ))}
                  </DropdownMenuSubContent>
                </DropdownMenuSub>
              )}
              <DropdownMenuItem onSelect={() => onReopen(instance)}>
                <ArrowCounterClockwiseIcon aria-hidden="true" />
                {copy.card.menu.reopen}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => onHistory(instance)}>
                <ClockCounterClockwiseIcon aria-hidden="true" />
                {copy.card.menu.history}
              </DropdownMenuItem>
              {owner.revealPath !== null && revealTabId !== null && (
                <DropdownMenuItem
                  onSelect={() => onReveal(instance, revealTabId)}
                >
                  <CrosshairIcon aria-hidden="true" />
                  {copy.card.menu.reveal}
                </DropdownMenuItem>
              )}
              <DropdownMenuSeparator />
              <DropdownMenuItem onSelect={() => onRename(instance)}>
                <PencilSimpleIcon aria-hidden="true" />
                {copy.card.menu.rename}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => onDuplicate(instance)}>
                <CopyIcon aria-hidden="true" />
                {copy.card.menu.duplicate}
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem
                variant="destructive"
                onSelect={() => onClose(instance)}
              >
                <TrashIcon aria-hidden="true" />
                {copy.card.menu.close}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </article>
    </li>
  );
}
