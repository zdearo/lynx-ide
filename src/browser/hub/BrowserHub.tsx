import { useEffect, useMemo, useState, type ReactNode } from "react";
import { toast } from "sonner";
import {
  ArrowCounterClockwiseIcon,
  ArrowLeftIcon,
  BrowsersIcon,
  ClockCounterClockwiseIcon,
  CopyIcon,
  CrosshairIcon,
  PencilSimpleIcon,
  SidebarSimpleIcon,
  SpinnerGapIcon,
  TrashIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";

import { TopStripContent } from "@/navigation/TopStrip";
import { commands, type BrowserInstanceInfo } from "@/bindings";
import { DotsThreeIcon, PlusIcon } from "@/components/icons/line-icons";
import { SidebarSearch } from "@/components/SidebarSearch";
import { SegmentedControl } from "@/components/SegmentedControl";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ScrollArea } from "@/components/ui/scroll-area";
import { ConnectedBrowserPane } from "@/browser/registry/ConnectedBrowserPane";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import { useBotsStore } from "@/bots/bots-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { cn } from "@/lib/utils";
import { shortcutLabel } from "@/platform-shortcuts";
import { copy as appCopy } from "@/ui-copy";
import { browserHubCopy } from "@/ui-copy/browser-hub";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import { BrowserCard } from "./BrowserCard";
import { BrowserCreateDialog } from "./BrowserCreateDialog";
import { BrowserHistoryDialog } from "./BrowserHistoryDialog";
import { BrowserCloseDialog, BrowserRenameDialog } from "./BrowserHubDialogs";
import {
  browserOwnerView,
  buildBrowserGroups,
  displayTitle,
  ownerKindOf,
  ownerWorktreePath,
  selectedInstanceTab,
  type BrowserHubContext,
  type BrowserHubFilter,
  type BrowserHubOwnerView,
} from "./browser-hub-model";
import { useBrowserReveal } from "./browser-reveal";

const copy = browserHubCopy.browserHub;

const FILTER_OPTIONS: readonly { value: BrowserHubFilter; label: string }[] = [
  { value: "all", label: copy.filters.all },
  { value: "personal", label: copy.filters.personal },
  { value: "projects", label: copy.filters.projects },
  { value: "agents", label: copy.filters.agents },
  { value: "bots", label: copy.filters.bots },
];

export function BrowserHub({
  onToggleSidebar,
}: {
  onToggleSidebar: () => void;
}) {
  const instances = useBrowserRegistry((state) => state.instances);
  const states = useBrowserRegistry((state) => state.states);
  const loading = useBrowserRegistry((state) => state.loading);
  const error = useBrowserRegistry((state) => state.error);
  const duplicateInstance = useBrowserRegistry(
    (state) => state.duplicateInstance,
  );
  const clearError = useBrowserRegistry((state) => state.clearError);
  const loadSnapshot = useBrowserRegistry((state) => state.loadSnapshot);
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const bots = useBotsStore((state) => state.bots);
  const loadBots = useBotsStore((state) => state.load);
  const [filter, setFilter] = useState<BrowserHubFilter>("all");
  const [query, setQuery] = useState("");
  const [openedId, setOpenedId] = useState<string | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [renameTarget, setRenameTarget] = useState<BrowserInstanceInfo | null>(
    null,
  );
  const [closeTarget, setCloseTarget] = useState<BrowserInstanceInfo | null>(
    null,
  );
  const [historyTarget, setHistoryTarget] =
    useState<BrowserInstanceInfo | null>(null);

  useEffect(() => {
    if (bots === null) void loadBots().catch(() => undefined);
  }, [bots, loadBots]);

  const context = useMemo<BrowserHubContext>(
    () => ({ repos, worktrees, bots }),
    [repos, worktrees, bots],
  );
  const groups = useMemo(
    () => buildBrowserGroups(instances, states, context, filter, query),
    [instances, states, context, filter, query],
  );
  const opened =
    openedId === null
      ? null
      : (instances.find((instance) => instance.id === openedId) ?? null);
  const openedOwner = useMemo<BrowserHubOwnerView | null>(
    () => (opened === null ? null : browserOwnerView(opened, context)),
    [opened, context],
  );

  function openHere(
    instance: BrowserInstanceInfo,
    tabId: string | null = null,
  ) {
    setOpenedId(instance.id);
    const registry = useBrowserRegistry.getState();
    if (tabId !== null) {
      registry.clearError();
      void unwrap(commands.browserTabOpen(tabId, false))
        .then((state) => {
          useBrowserRegistry.getState().applyTabState(state);
        })
        .catch((failure) => {
          useBrowserRegistry.getState().setFailure(failure);
        });
      return;
    }
    void registry.openInstance(instance.id).catch(() => undefined);
  }

  function revealInCanvas(
    instance: BrowserInstanceInfo,
    tabId?: string | null,
  ) {
    const path = ownerWorktreePath(instance);
    if (path === null) return;
    const targetTabId = tabId ?? selectedInstanceTab(instance)?.id ?? null;
    useBrowserReveal
      .getState()
      .reveal(path, instance.id, targetTabId ?? undefined);
  }

  async function reopenClosedTab(instance: BrowserInstanceInfo) {
    try {
      useBrowserRegistry.getState().clearError();
      const tab = await unwrap(commands.browserTabReopen(instance.id));
      if (tab === null) {
        toast.info(copy.reopen.none);
        return;
      }
      useBrowserRegistry.getState().applyTabCreated(tab);
      setOpenedId(instance.id);
    } catch (failure) {
      toast.error(copy.reopen.failed, {
        description: errorMessage(failure),
      });
    }
  }

  async function openHistoryEntry(instance: BrowserInstanceInfo, url: string) {
    try {
      useBrowserRegistry.getState().clearError();
      const tab = await unwrap(
        commands.browserTabCreate(instance.id, url, true),
      );
      useBrowserRegistry.getState().applyTabCreated(tab);
      setOpenedId(instance.id);
    } catch (failure) {
      useBrowserRegistry.getState().setFailure(failure);
      throw failure;
    }
  }

  async function duplicate(instance: BrowserInstanceInfo) {
    try {
      const copied = await duplicateInstance(instance.id);
      if (copied === null) {
        const detail = useBrowserRegistry.getState().error;
        toast.error(
          copy.duplicateFailed,
          detail ? { description: detail } : undefined,
        );
      }
    } catch (failure) {
      toast.error(copy.duplicateFailed, {
        description: errorMessage(failure),
      });
    }
  }

  const cardActions = {
    onOpen: openHere,
    onReveal: revealInCanvas,
    onReopen: (instance: BrowserInstanceInfo) => void reopenClosedTab(instance),
    onHistory: (instance: BrowserInstanceInfo) => setHistoryTarget(instance),
    onRename: (instance: BrowserInstanceInfo) => setRenameTarget(instance),
    onDuplicate: (instance: BrowserInstanceInfo) => void duplicate(instance),
    onClose: (instance: BrowserInstanceInfo) => setCloseTarget(instance),
  };

  return (
    <main className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-background text-foreground">
      {openedId !== null ? (
        opened !== null && openedOwner !== null ? (
          <>
            <OpenHeader
              instance={opened}
              owner={openedOwner}
              onBack={() => setOpenedId(null)}
              onToggleSidebar={onToggleSidebar}
              onReveal={revealInCanvas}
              onReopen={(instance) => void reopenClosedTab(instance)}
              onHistory={(instance) => setHistoryTarget(instance)}
              onRename={(instance) => setRenameTarget(instance)}
              onDuplicate={(instance) => void duplicate(instance)}
              onClose={(instance) => setCloseTarget(instance)}
            />
            <div className="relative flex min-h-0 min-w-0 flex-1">
              <ConnectedBrowserPane
                key={opened.id}
                instanceId={opened.id}
                active
                visible
                className="size-full"
              />
            </div>
          </>
        ) : (
          <MissingOpen
            onBack={() => setOpenedId(null)}
            onToggleSidebar={onToggleSidebar}
          />
        )
      ) : (
        <>
          <GalleryHeader
            count={instances.length}
            onToggleSidebar={onToggleSidebar}
            onCreate={() => setCreateOpen(true)}
          />
          <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-hairline bg-sidebar px-3 py-2">
            <div className="min-w-48 max-w-md flex-1">
              <SidebarSearch
                compact
                aria-label={copy.searchLabel}
                placeholder={copy.searchPlaceholder}
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
            </div>
            <SegmentedControl
              label={copy.filtersLabel}
              options={FILTER_OPTIONS}
              value={filter}
              onChange={setFilter}
            />
          </div>
          <ScrollArea className="min-h-0 flex-1 [&>div]:block!">
            <div className="mx-auto w-full max-w-[1600px] px-3 py-4 sm:px-5">
              {instances.length > 0 && error !== null && (
                <div
                  role="alert"
                  className="mb-4 flex items-start gap-2 rounded-md border border-destructive/30 bg-destructive/10 px-3 py-2 text-nested text-destructive"
                >
                  <p className="min-w-0 flex-1 wrap-anywhere">{error}</p>
                  <Button
                    type="button"
                    size="xs"
                    variant="ghost"
                    onClick={clearError}
                  >
                    {copy.dismissError}
                  </Button>
                </div>
              )}
              {instances.length === 0 && loading ? (
                <HubCentered
                  icon={
                    <SpinnerGapIcon
                      aria-hidden="true"
                      className="animate-spin"
                    />
                  }
                  title={copy.loading}
                  role="status"
                />
              ) : instances.length === 0 && error !== null ? (
                <HubCentered
                  icon={<WarningCircleIcon aria-hidden="true" />}
                  title={copy.errorTitle}
                  body={error || copy.loadFailed}
                  role="alert"
                >
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    onClick={() => void loadSnapshot()}
                  >
                    {copy.retry}
                  </Button>
                </HubCentered>
              ) : groups.length === 0 ? (
                instances.length === 0 ? (
                  <HubCentered
                    icon={<BrowsersIcon weight="regular" aria-hidden="true" />}
                    title={copy.empty.title}
                    body={copy.empty.body}
                  >
                    <Button
                      type="button"
                      size="sm"
                      onClick={() => setCreateOpen(true)}
                    >
                      <PlusIcon className="size-3.5" />
                      {copy.newBrowser}
                    </Button>
                  </HubCentered>
                ) : (
                  <HubCentered
                    icon={<BrowsersIcon weight="regular" aria-hidden="true" />}
                    title={copy.empty.filteredTitle}
                    body={copy.empty.filteredBody}
                  >
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      onClick={() => {
                        setFilter("all");
                        setQuery("");
                      }}
                    >
                      {copy.empty.clearFilters}
                    </Button>
                  </HubCentered>
                )
              ) : (
                groups.map((group, index) => (
                  <section
                    key={group.key}
                    aria-labelledby={`browser-hub-group-${index}`}
                    className="mb-7 last:mb-0"
                  >
                    <div className="mb-2 flex min-w-0 items-baseline gap-2">
                      <h2
                        id={`browser-hub-group-${index}`}
                        className="min-w-0 truncate text-meta font-semibold tracking-wide text-muted-foreground uppercase"
                      >
                        {group.title}
                      </h2>
                      <span className="shrink-0 text-meta text-muted-foreground tabular-nums">
                        {group.items.length}
                      </span>
                    </div>
                    <ul className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3 2xl:grid-cols-4">
                      {group.items.map((card) => (
                        <BrowserCard
                          key={card.instance.id}
                          card={card}
                          {...cardActions}
                        />
                      ))}
                    </ul>
                  </section>
                ))
              )}
            </div>
          </ScrollArea>
        </>
      )}

      {createOpen && (
        <BrowserCreateDialog
          onClose={() => setCreateOpen(false)}
          onCreated={(instance) => {
            setCreateOpen(false);
            setQuery("");
            const kind = ownerKindOf(instance.owner);
            setFilter(
              kind === "workspace"
                ? "projects"
                : kind === "bot"
                  ? "bots"
                  : "personal",
            );
            openHere(instance);
          }}
        />
      )}
      {renameTarget !== null && (
        <BrowserRenameDialog
          key={renameTarget.id}
          instance={renameTarget}
          onClose={() => setRenameTarget(null)}
        />
      )}
      {closeTarget !== null && (
        <BrowserCloseDialog
          key={closeTarget.id}
          instance={closeTarget}
          onClose={() => setCloseTarget(null)}
          onClosed={(instanceId) => {
            setCloseTarget(null);
            if (openedId === instanceId) setOpenedId(null);
          }}
        />
      )}
      {historyTarget !== null && (
        <BrowserHistoryDialog
          key={historyTarget.id}
          instance={historyTarget}
          onClose={() => setHistoryTarget(null)}
          onOpenEntry={(url) => openHistoryEntry(historyTarget, url)}
        />
      )}
    </main>
  );
}

function GalleryHeader({
  count,
  onToggleSidebar,
  onCreate,
}: {
  count: number;
  onToggleSidebar: () => void;
  onCreate: () => void;
}) {
  return (
    <TopStripContent slot="page">
      <header className="flex min-w-0 flex-1 items-center gap-3">
        <TooltipIconButton
          label={appCopy.sidebar.toggle}
          shortcut={shortcutLabel("toggleSidebar")}
          className="min-[581px]:hidden"
          onClick={onToggleSidebar}
        >
          <SidebarSimpleIcon />
        </TooltipIconButton>
        <div className="flex h-7 min-w-0 items-center gap-2 rounded-md bg-muted px-2">
          <BrowsersIcon
            aria-hidden="true"
            className="size-4 shrink-0 text-muted-foreground"
          />
          <h1 className="truncate text-ui font-semibold">{copy.title}</h1>
          {count > 0 && (
            <span className="shrink-0 text-meta text-muted-foreground tabular-nums">
              {copy.count(count)}
            </span>
          )}
        </div>
        <div className="ml-auto flex shrink-0 items-center">
          <Button type="button" size="sm" onClick={onCreate}>
            <PlusIcon className="size-3.5" />
            {copy.newBrowser}
          </Button>
        </div>
      </header>
    </TopStripContent>
  );
}

function OpenHeader({
  instance,
  owner,
  onBack,
  onToggleSidebar,
  onReveal,
  onReopen,
  onHistory,
  onRename,
  onDuplicate,
  onClose,
}: {
  instance: BrowserInstanceInfo;
  owner: BrowserHubOwnerView;
  onBack: () => void;
  onToggleSidebar: () => void;
  onReveal: (instance: BrowserInstanceInfo) => void;
  onReopen: (instance: BrowserInstanceInfo) => void;
  onHistory: (instance: BrowserInstanceInfo) => void;
  onRename: (instance: BrowserInstanceInfo) => void;
  onDuplicate: (instance: BrowserInstanceInfo) => void;
  onClose: (instance: BrowserInstanceInfo) => void;
}) {
  const title = displayTitle(instance.title) || copy.card.untitled;
  return (
    <TopStripContent slot="page">
      <header className="flex min-w-0 flex-1 items-center gap-2">
        <TooltipIconButton label={copy.open.back} onClick={onBack}>
          <ArrowLeftIcon />
        </TooltipIconButton>
        <TooltipIconButton
          label={appCopy.sidebar.toggle}
          shortcut={shortcutLabel("toggleSidebar")}
          className="min-[581px]:hidden"
          onClick={onToggleSidebar}
        >
          <SidebarSimpleIcon />
        </TooltipIconButton>
        <div className="min-w-0 flex-1">
          <h1 className="truncate text-ui font-semibold">{title}</h1>
          <p className="truncate text-meta text-muted-foreground">
            {owner.ownerLabel}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-0.5">
          {owner.revealPath !== null && instance.tabs.length > 0 && (
            <TooltipIconButton
              label={copy.open.reveal}
              onClick={() => onReveal(instance)}
            >
              <CrosshairIcon />
            </TooltipIconButton>
          )}
          <TooltipIconButton
            label={copy.open.history}
            onClick={() => onHistory(instance)}
          >
            <ClockCounterClockwiseIcon />
          </TooltipIconButton>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <TooltipIconButton label={copy.open.actions}>
                <DotsThreeIcon />
              </TooltipIconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="min-w-48">
              <DropdownMenuItem onSelect={() => onReopen(instance)}>
                <ArrowCounterClockwiseIcon aria-hidden="true" />
                {copy.open.reopen}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
          <TooltipIconButton
            label={copy.open.rename}
            onClick={() => onRename(instance)}
          >
            <PencilSimpleIcon />
          </TooltipIconButton>
          <TooltipIconButton
            label={copy.open.duplicate}
            onClick={() => onDuplicate(instance)}
          >
            <CopyIcon />
          </TooltipIconButton>
          <TooltipIconButton
            label={copy.open.close}
            className="hover:text-destructive"
            onClick={() => onClose(instance)}
          >
            <TrashIcon />
          </TooltipIconButton>
        </div>
      </header>
    </TopStripContent>
  );
}

function MissingOpen({
  onBack,
  onToggleSidebar,
}: {
  onBack: () => void;
  onToggleSidebar: () => void;
}) {
  return (
    <>
      <TopStripContent slot="page">
        <header className="flex min-w-0 flex-1 items-center gap-2">
          <TooltipIconButton label={copy.open.back} onClick={onBack}>
            <ArrowLeftIcon />
          </TooltipIconButton>
          <TooltipIconButton
            label={appCopy.sidebar.toggle}
            shortcut={shortcutLabel("toggleSidebar")}
            className="min-[581px]:hidden"
            onClick={onToggleSidebar}
          >
            <SidebarSimpleIcon />
          </TooltipIconButton>
        </header>
      </TopStripContent>
      <HubCentered
        icon={<WarningCircleIcon aria-hidden="true" />}
        title={copy.open.missingTitle}
        body={copy.open.missingBody}
      >
        <Button type="button" size="sm" variant="outline" onClick={onBack}>
          {copy.open.back}
        </Button>
      </HubCentered>
    </>
  );
}

function HubCentered({
  icon,
  title,
  body,
  children,
  role,
}: {
  icon?: ReactNode;
  title: string;
  body?: string;
  children?: ReactNode;
  role?: "alert" | "status";
}) {
  return (
    <div
      className={cn(
        "flex min-h-[min(24rem,70vh)] w-full flex-col items-center justify-center px-6 text-center",
      )}
    >
      <div role={role} className="grid max-w-sm justify-items-center gap-2">
        {icon && (
          <span className="grid size-9 place-items-center rounded-lg bg-card text-muted-foreground">
            {icon}
          </span>
        )}
        <h2 className="text-ui font-semibold">{title}</h2>
        {body && <p className="text-nested text-muted-foreground">{body}</p>}
        {children && (
          <div className="mt-1 flex items-center gap-2">{children}</div>
        )}
      </div>
    </div>
  );
}
