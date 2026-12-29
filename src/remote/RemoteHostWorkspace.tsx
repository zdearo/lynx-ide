import { useEffect, useRef, useState } from "react";
import {
  DotsThreeIcon,
  ImageIcon,
  FolderIcon,
  LinkSimpleIcon,
  PlugsConnectedIcon,
  SidebarSimpleIcon,
  TerminalWindowIcon,
  WrenchIcon,
  TrashIcon,
} from "@phosphor-icons/react";

import { TopStripContent } from "@/navigation/TopStrip";
import { commands } from "@/bindings";
import { BrowserView } from "@/browser/BrowserView";
import { useBrowserStore } from "@/browser/browser-store";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { useNavigationStore } from "@/navigation/navigation-store";
import {
  AddHostDialog,
  ConfirmRemoteAction,
  EditServerDirectoryDialog,
  PrepareHostDialog,
  RemoteProblem,
} from "@/remote/RemoteForms";
import { HostStatus } from "@/remote/RemotePanel";
import {
  RemotePreviewPane,
  type PreviewPage,
} from "@/remote/RemotePreviewPane";
import { RemoteTerminalPane } from "@/remote/RemoteTerminalPane";
import type { Host } from "@/remote/remote-contract";
import { useRemoteStore } from "@/remote/remote-ipc";
import { previewKey } from "@/remote/remote-store";
import { forgetRemoteShell, remoteHostShellId } from "@/remote/remote-terminal";
import { SidebarEntityIcon } from "@/sidebar-icons/SidebarEntityIcon";
import { SidebarIconDialog } from "@/sidebar-icons/SidebarIconDialog";
import { remoteCopy as copy } from "@/ui-copy/remote";
import { sidebarIconCopy } from "@/ui-copy/sidebar-icons";

const PREVIEW_REFRESH_MS = 2200;

interface HostToolbarProps {
  host: Host | undefined;
  hostsVisible: boolean;
  onToggleSidebar?: () => void;
}

export function RemoteHostWorkspace({
  onToggleSidebar,
  hostsVisible,
}: Omit<HostToolbarProps, "host">) {
  const host = useRemoteStore((s) =>
    s.hosts.find((item) => item.id === s.hostId),
  );
  const hostList = useRemoteStore((s) => s.hostList);
  const priorBrowserPage = useRef<number | null>(null);
  const [tab, setTab] = useState("terminal");

  useEffect(() => {
    const remote = useRemoteStore.getState();
    void remote.load().then(() => remote.refreshPreviews());
    const timer = window.setInterval(() => {
      if (
        document.visibilityState === "visible" &&
        useRemoteStore.getState().hosts.length
      ) {
        void remote.refreshPreviews();
        void remote.refreshHostStatus();
      }
    }, PREVIEW_REFRESH_MS);
    return () => {
      window.clearInterval(timer);
      const prior = priorBrowserPage.current;
      const browser = useBrowserStore.getState();
      if (prior !== null && browser.open && browser.state.page !== prior) {
        void unwrap(commands.browserPageShow(prior)).then(
          (state) => {
            if (useNavigationStore.getState().activeView !== "remote") {
              useBrowserStore.getState().apply(state);
            }
          },
          () => {},
        );
      }
    };
  }, []);

  return (
    <main className="flex min-h-0 min-w-0 flex-1 flex-col">
      <HostToolbar
        key={`toolbar:${host?.id ?? "none"}`}
        host={host}
        onToggleSidebar={onToggleSidebar}
        hostsVisible={hostsVisible}
      />
      {hostList?.phase === "error" && (
        <RemoteProblem message={hostList.error}>
          <Button
            variant="outline"
            size="xs"
            onClick={() => void useRemoteStore.getState().load()}
          >
            {copy.retry}
          </Button>
        </RemoteProblem>
      )}
      {host ? (
        <HostTools
          key={`tools:${host.id}`}
          hostId={host.id}
          tab={tab}
          onTabChange={setTab}
          onBeforeOpen={() => {
            const browser = useBrowserStore.getState();
            if (priorBrowserPage.current === null && browser.open) {
              priorBrowserPage.current = browser.state.page;
            }
          }}
        />
      ) : (
        <p role="status" className="p-4 text-ui text-muted-foreground">
          {hostList?.phase === "loading" ? copy.load : copy.addFirstHost}
        </p>
      )}
    </main>
  );
}

function HostTools({
  hostId,
  tab,
  onTabChange,
  onBeforeOpen,
}: {
  hostId: string;
  tab: string;
  onTabChange: (tab: string) => void;
  onBeforeOpen: () => void;
}) {
  const [page, setPage] = useState<PreviewPage | null>(null);
  const displayedPage = useBrowserStore((s) => s.state.page);
  const activeTunnel = useRemoteStore((s) =>
    page ? s.previews[previewKey(page.hostId, page.port)] : undefined,
  );
  const showing =
    page?.hostId === hostId &&
    page.pageId === displayedPage &&
    activeTunnel?.tunnel?.id === page.tunnelId &&
    activeTunnel.phase !== "stopping";

  if (showing) {
    // BrowserService retains the page, including its current path, across
    // reconnect. Resuming the tunnel need not reload or resubmit a page.
    const reconnecting =
      activeTunnel.phase === "starting" || activeTunnel.phase === "connecting";
    return (
      <div className="relative min-h-0 flex-1">
        <BrowserView
          previewOnly
          onReturn={() => setPage(null)}
          previewRecovery={
            activeTunnel.phase === "ready"
              ? undefined
              : {
                  reconnecting,
                  detail: reconnecting
                    ? undefined
                    : (activeTunnel.error ??
                      activeTunnel.tunnel?.detail ??
                      undefined),
                  reconnect: () =>
                    void useRemoteStore
                      .getState()
                      .startPreview(page.hostId, page.port),
                }
          }
        />
      </div>
    );
  }

  return (
    <Tabs
      value={tab}
      onValueChange={onTabChange}
      className="min-h-0 flex-1 gap-0"
    >
      <div className="shrink-0 bg-sidebar px-3 pb-2">
        <TabsList aria-label={copy.hostTabs}>
          <TabsTrigger value="terminal">
            <TerminalWindowIcon aria-hidden="true" />
            {copy.terminal}
          </TabsTrigger>
          <TabsTrigger value="preview">
            <LinkSimpleIcon aria-hidden="true" />
            {copy.preview}
          </TabsTrigger>
        </TabsList>
      </div>
      <TabsContent value="terminal" className="min-h-0">
        <RemoteTerminalPane hostId={hostId} />
      </TabsContent>
      <TabsContent value="preview" className="min-h-0 overflow-auto">
        <RemotePreviewPane
          hostId={hostId}
          onBeforeOpen={onBeforeOpen}
          onOpenPage={setPage}
        />
      </TabsContent>
    </Tabs>
  );
}

function HostToolbar({
  host,
  hostsVisible,
  onToggleSidebar,
}: HostToolbarProps) {
  const hosts = useRemoteStore((s) => s.hosts);
  const probe = useRemoteStore((s) => host && s.probes[host.id]);
  const hostHasProjects = useRemoteStore((s) =>
    s.checkouts.some((item) => item.hostId === host?.id),
  );
  const [confirm, setConfirm] = useState(false);
  const [editingIcon, setEditingIcon] = useState(false);
  const [editingDirectory, setEditingDirectory] = useState(false);
  const [preparing, setPreparing] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [error, setError] = useState<string>();
  const menuTrigger = useRef<HTMLButtonElement>(null);
  const openingDialog = useRef(false);

  const forgetHost = async () => {
    if (!host || hostHasProjects || removing) return;
    setError(undefined);
    setRemoving(true);
    try {
      await useRemoteStore.getState().removeHost(host.id);
      if (
        !useRemoteStore.getState().hosts.some((item) => item.id === host.id)
      ) {
        forgetRemoteShell(remoteHostShellId(host.id));
      }
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setRemoving(false);
    }
  };

  return (
    <>
      <TopStripContent slot="page">
        <header className="flex min-w-0 flex-1 items-center gap-3">
          <div className="flex shrink-0 items-center gap-2">
            {onToggleSidebar && (
              <TooltipIconButton
                label={hostsVisible ? copy.hideHosts : copy.showHosts}
                onClick={onToggleSidebar}
                aria-expanded={hostsVisible}
                className="min-[581px]:hidden"
              >
                <SidebarSimpleIcon aria-hidden="true" />
              </TooltipIconButton>
            )}
            <h1 className="flex h-7 items-center rounded-md bg-muted px-2 text-ui font-medium">
              {copy.title}
            </h1>
          </div>
          {host && !hostsVisible && (
            <>
              <Select
                value={host.id}
                onValueChange={(value) =>
                  useRemoteStore.getState().selectHost(value)
                }
              >
                <SelectTrigger
                  aria-label={copy.host}
                  size="sm"
                  className="max-w-32 min-w-0 sm:max-w-48"
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent position="popper" align="start">
                  {hosts.map((entry) => (
                    <SelectItem key={entry.id} value={entry.id}>
                      <SidebarEntityIcon kind="host" id={entry.id} />
                      <span className="truncate">{entry.label}</span>
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </>
          )}
          {host && !hostsVisible && (
            <HostStatus phase={host.status ?? "offline"} />
          )}
          <div className="ml-auto flex shrink-0 items-center gap-1">
            {!hostsVisible && <AddHostDialog compact={!!host} />}
            {host && (
              <DropdownMenu modal={false}>
                <DropdownMenuTrigger asChild>
                  <TooltipIconButton
                    label={copy.actions}
                    ref={menuTrigger}
                    size="icon-sm"
                  >
                    <DotsThreeIcon aria-hidden="true" weight="bold" />
                  </TooltipIconButton>
                </DropdownMenuTrigger>
                <DropdownMenuContent
                  align="end"
                  className="w-52"
                  onCloseAutoFocus={(event) => {
                    if (openingDialog.current) {
                      event.preventDefault();
                      openingDialog.current = false;
                    }
                  }}
                >
                  <DropdownMenuItem
                    disabled={probe?.phase === "checking"}
                    onSelect={() =>
                      void useRemoteStore.getState().probe(host.id)
                    }
                  >
                    <PlugsConnectedIcon aria-hidden="true" />
                    {copy.checkHost}
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    onSelect={() => {
                      openingDialog.current = true;
                      setPreparing(true);
                    }}
                  >
                    <WrenchIcon aria-hidden="true" />
                    {copy.setup.title}
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    onSelect={() => {
                      openingDialog.current = true;
                      setEditingIcon(true);
                    }}
                  >
                    <ImageIcon aria-hidden />
                    {sidebarIconCopy.change}
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    onSelect={() => {
                      openingDialog.current = true;
                      setEditingDirectory(true);
                    }}
                  >
                    <FolderIcon aria-hidden="true" />
                    {copy.editServerDirectory}
                  </DropdownMenuItem>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    variant="destructive"
                    disabled={removing || hostHasProjects}
                    onSelect={() => {
                      openingDialog.current = true;
                      setConfirm(true);
                    }}
                  >
                    <TrashIcon aria-hidden="true" />
                    {copy.removeHost}
                  </DropdownMenuItem>
                  {hostHasProjects && (
                    <p className="px-1.5 py-1 text-meta text-muted-foreground">
                      {copy.hostHasProjects}
                    </p>
                  )}
                </DropdownMenuContent>
              </DropdownMenu>
            )}
          </div>
        </header>
      </TopStripContent>
      {host && editingDirectory && (
        <EditServerDirectoryDialog
          host={host}
          control={{
            open: editingDirectory,
            onOpenChange: setEditingDirectory,
            onCloseAutoFocus(event) {
              event.preventDefault();
              menuTrigger.current?.focus();
            },
          }}
        />
      )}
      {host && editingIcon && (
        <SidebarIconDialog
          kind="host"
          id={host.id}
          name={host.label}
          onClose={() => setEditingIcon(false)}
          onRestoreFocus={() => menuTrigger.current?.focus()}
        />
      )}
      {host && (
        <PrepareHostDialog
          alias={host.alias}
          control={{
            open: preparing,
            onOpenChange: setPreparing,
            onCloseAutoFocus(event) {
              event.preventDefault();
              menuTrigger.current?.focus();
            },
          }}
          onReady={async () => {
            useRemoteStore.getState().recordHostReachable(host.id);
            setPreparing(false);
          }}
        />
      )}
      {host && (
        <ConfirmRemoteAction
          label={copy.removeHost}
          title={copy.removeHostTitle}
          description={copy.removeHostOnlyDescription}
          disabled={removing || hostHasProjects}
          onAction={() => void forgetHost()}
          control={{
            open: confirm,
            onOpenChange: setConfirm,
            onCloseAutoFocus(event) {
              event.preventDefault();
              menuTrigger.current?.focus();
            },
          }}
        />
      )}
      {(host?.connectionDetail ?? probe?.detail) && (
        <RemoteProblem
          message={host?.connectionDetail ?? probe?.detail ?? ""}
        />
      )}
      {error && <RemoteProblem message={error} />}
    </>
  );
}
