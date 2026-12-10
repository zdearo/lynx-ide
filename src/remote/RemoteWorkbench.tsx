import { useEffect, useRef, useState } from "react";
import {
  FolderSimpleIcon,
  GitBranchIcon,
  LinkSimpleIcon,
  SidebarSimpleIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";

import { commands } from "@/bindings";
import { BrowserView } from "@/browser/BrowserView";
import { useBrowserStore } from "@/browser/browser-store";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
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
import { RemoteFilesPane } from "@/remote/RemoteFilesPane";
import {
  AddHostDialog,
  ConfirmRemoteAction,
  OpenCheckoutDialog,
  RemoteProblem,
} from "@/remote/RemoteForms";
import { RemoteGitPane } from "@/remote/RemoteGitPane";
import { HostStatus } from "@/remote/RemotePanel";
import {
  RemotePreviewPane,
  type PreviewPage,
} from "@/remote/RemotePreviewPane";
import { RemoteTerminalPane } from "@/remote/RemoteTerminalPane";
import { useRemoteStore } from "@/remote/remote-ipc";
import { checkoutHasDraft, previewKey } from "@/remote/remote-store";
import { forgetRemoteShell } from "@/remote/remote-terminal";
import { remoteCopy as copy } from "@/ui-copy/remote";

const PREVIEW_REFRESH_MS = 2200;

export function RemoteWorkbench({
  onToggleSidebar,
}: {
  onToggleSidebar?: () => void;
}) {
  const hosts = useRemoteStore((s) => s.hosts);
  const host = useRemoteStore((s) =>
    s.hosts.find((item) => item.id === s.hostId),
  );
  const hostList = useRemoteStore((s) => s.hostList);
  const checkoutList = useRemoteStore((s) => s.checkoutList);
  const checkouts = useRemoteStore((s) => s.checkouts);
  const chosen = useRemoteStore((s) =>
    host ? s.checkoutByHost[host.id] : undefined,
  );
  const hostCheckouts = checkouts.filter((item) => item.hostId === host?.id);
  const checkout =
    hostCheckouts.find((item) => item.id === chosen) ?? hostCheckouts[0];
  const probe = useRemoteStore((s) => host && s.probes[host.id]);
  const dirtyCheckout = useRemoteStore(
    (s) => !!checkout && checkoutHasDraft(s.documents, checkout.id),
  );
  const dirtyHost = useRemoteStore((s) =>
    hostCheckouts.some((item) => checkoutHasDraft(s.documents, item.id)),
  );
  const priorBrowserPage = useRef<number | null>(null);
  const [tab, setTab] = useState("files");
  const [page, setPage] = useState<PreviewPage | null>(null);
  const [removing, setRemoving] = useState(false);
  const [removeError, setRemoveError] = useState<string>();
  const displayedPage = useBrowserStore((s) => s.state.page);
  const activeTunnel = useRemoteStore((s) =>
    page ? s.previews[previewKey(page.hostId, page.port)] : undefined,
  );
  const showBrowser =
    page &&
    page.checkoutId === checkout?.id &&
    page.pageId === displayedPage &&
    activeTunnel?.phase === "ready" &&
    activeTunnel.tunnel?.id === page.tunnelId;

  useEffect(() => {
    const remote = useRemoteStore.getState();
    void remote.load().then(() => remote.refreshPreviews());
    const timer = window.setInterval(() => {
      if (
        document.visibilityState === "visible" &&
        useRemoteStore.getState().hosts.length
      )
        void remote.refreshPreviews();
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

  const refresh = () => void useRemoteStore.getState().load();

  return (
    <main className="flex min-h-0 min-w-0 flex-1 flex-col">
      <header className="flex shrink-0 flex-wrap items-center gap-2 border-b border-hairline bg-sidebar px-3 py-2">
        {onToggleSidebar && (
          <TooltipIconButton label={copy.hosts} onClick={onToggleSidebar}>
            <SidebarSimpleIcon aria-hidden="true" />
          </TooltipIconButton>
        )}
        <h1 className="mr-auto text-ui font-semibold">{copy.title}</h1>
        {host && (
          <>
            <Select
              value={host.id}
              onValueChange={(value) => {
                setRemoveError(undefined);
                setPage(null);
                useRemoteStore.getState().selectHost(value);
              }}
            >
              <SelectTrigger
                aria-label={copy.host}
                className="min-w-24 max-w-48"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {hosts.map((entry) => (
                  <SelectItem key={entry.id} value={entry.id}>
                    {entry.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <HostStatus phase={probe?.phase ?? "unknown"} />
            <Button
              variant="ghost"
              size="sm"
              disabled={probe?.phase === "checking"}
              onClick={() => void useRemoteStore.getState().probe(host.id)}
            >
              {copy.checkHost}
            </Button>
          </>
        )}
        <AddHostDialog />
      </header>
      {hostList?.phase === "error" && (
        <RemoteProblem message={hostList.error}>
          <Button variant="outline" size="xs" onClick={refresh}>
            {copy.retry}
          </Button>
        </RemoteProblem>
      )}
      {checkoutList?.phase === "error" && (
        <RemoteProblem message={checkoutList.error}>
          <Button variant="outline" size="xs" onClick={refresh}>
            {copy.retry}
          </Button>
        </RemoteProblem>
      )}
      {probe?.detail && <RemoteProblem message={probe.detail} />}
      {removeError && <RemoteProblem message={removeError} />}
      {host ? (
        <>
          <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-hairline px-3 py-2">
            <div className="min-w-0 flex-1">
              {checkout && (
                <Select
                  value={checkout.id}
                  onValueChange={(value) => {
                    setRemoveError(undefined);
                    setPage(null);
                    useRemoteStore.getState().selectCheckout(value);
                  }}
                >
                  <SelectTrigger
                    aria-label={copy.pickCheckout}
                    className="min-w-0 max-w-xs font-mono text-nested"
                  >
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {hostCheckouts.map((entry) => (
                      <SelectItem key={entry.id} value={entry.id}>
                        {entry.checkout.path}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            </div>
            <OpenCheckoutDialog
              key={host.id}
              hostId={host.id}
              hostLabel={host.label}
            />
            {checkout && (
              <ConfirmRemoteAction
                label={copy.removeCheckout}
                title={copy.removeCheckoutTitle}
                description={copy.removeCheckoutDescription}
                disabled={removing || dirtyCheckout}
                onAction={() => {
                  setRemoveError(undefined);
                  setRemoving(true);
                  void useRemoteStore
                    .getState()
                    .forgetCheckout(checkout.id)
                    .then(() => {
                      if (
                        !useRemoteStore
                          .getState()
                          .checkouts.some((item) => item.id === checkout.id)
                      ) {
                        forgetRemoteShell(checkout.id);
                      }
                    })
                    .catch((failure: unknown) =>
                      setRemoveError(errorMessage(failure)),
                    )
                    .finally(() => setRemoving(false));
                }}
              />
            )}
            <ConfirmRemoteAction
              label={copy.removeHost}
              title={copy.removeHostTitle}
              description={copy.removeHostDescription}
              disabled={removing || dirtyHost}
              onAction={() => {
                setRemoveError(undefined);
                setRemoving(true);
                void useRemoteStore
                  .getState()
                  .removeHost(host.id)
                  .then(() => {
                    if (
                      !useRemoteStore
                        .getState()
                        .hosts.some((item) => item.id === host.id)
                    ) {
                      for (const item of hostCheckouts)
                        forgetRemoteShell(item.id);
                    }
                  })
                  .catch((failure: unknown) =>
                    setRemoveError(errorMessage(failure)),
                  )
                  .finally(() => setRemoving(false));
              }}
            />
            {dirtyHost && (
              <span className="basis-full text-meta text-muted-foreground">
                {copy.dirtyCheckout}
              </span>
            )}
          </div>
          {showBrowser ? (
            <div className="relative min-h-0 flex-1">
              <BrowserView previewOnly onReturn={() => setPage(null)} />
            </div>
          ) : (
            <Tabs
              key={checkout?.id ?? host.id}
              value={checkout ? tab : "preview"}
              onValueChange={setTab}
              className="min-h-0 flex-1 gap-0"
            >
              <div className="shrink-0 border-b border-hairline bg-sidebar px-3">
                <TabsList variant="line" aria-label={copy.tabs}>
                  <TabsTrigger value="files" disabled={!checkout}>
                    <FolderSimpleIcon aria-hidden="true" />
                    {copy.files}
                  </TabsTrigger>
                  <TabsTrigger value="git" disabled={!checkout}>
                    <GitBranchIcon aria-hidden="true" />
                    {copy.git}
                  </TabsTrigger>
                  <TabsTrigger value="terminal" disabled={!checkout}>
                    <TerminalWindowIcon aria-hidden="true" />
                    {copy.terminal}
                  </TabsTrigger>
                  <TabsTrigger value="preview">
                    <LinkSimpleIcon aria-hidden="true" />
                    {copy.preview}
                  </TabsTrigger>
                </TabsList>
              </div>
              {checkout ? (
                <>
                  <TabsContent value="files" className="min-h-0">
                    <RemoteFilesPane checkoutId={checkout.id} />
                  </TabsContent>
                  <TabsContent value="git" className="min-h-0">
                    <RemoteGitPane workspace={checkout} />
                  </TabsContent>
                  <TabsContent value="terminal" className="min-h-0">
                    <RemoteTerminalPane checkoutId={checkout.id} />
                  </TabsContent>
                </>
              ) : (
                <p className="border-b border-hairline px-4 py-3 text-ui text-muted-foreground">
                  {copy.noCheckout}
                </p>
              )}
              <TabsContent value="preview" className="min-h-0 overflow-auto">
                <RemotePreviewPane
                  key={`${host.id}:${checkout?.id ?? ""}`}
                  hostId={host.id}
                  checkoutId={checkout?.id ?? null}
                  onBeforeOpen={() => {
                    const browser = useBrowserStore.getState();
                    if (priorBrowserPage.current === null && browser.open) {
                      priorBrowserPage.current = browser.state.page;
                    }
                  }}
                  onOpenPage={setPage}
                />
              </TabsContent>
            </Tabs>
          )}
        </>
      ) : (
        <p role="status" className="p-4 text-ui text-muted-foreground">
          {hostList?.phase === "loading" ? copy.load : copy.addFirstHost}
        </p>
      )}
    </main>
  );
}
