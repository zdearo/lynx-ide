import { useEffect, useRef, useState } from "react";
import {
  FolderSimpleIcon,
  GitBranchIcon,
  LinkSimpleIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";

import { commands } from "@/bindings";
import { BrowserView } from "@/browser/BrowserView";
import { useBrowserStore } from "@/browser/browser-store";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { unwrap } from "@/lib/ipc-result";
import { useNavigationStore } from "@/navigation/navigation-store";
import { RemoteFilesPane } from "@/remote/RemoteFilesPane";
import { RemoteProblem } from "@/remote/RemoteForms";
import { RemoteGitPane } from "@/remote/RemoteGitPane";
import {
  RemotePreviewPane,
  type PreviewPage,
} from "@/remote/RemotePreviewPane";
import { RemoteTerminalPane } from "@/remote/RemoteTerminalPane";
import { RemoteToolbar } from "@/remote/RemoteToolbar";
import { useRemoteStore } from "@/remote/remote-ipc";
import { previewKey } from "@/remote/remote-store";
import { remoteCopy as copy } from "@/ui-copy/remote";

const PREVIEW_REFRESH_MS = 2200;

export function RemoteWorkbench({
  onToggleSidebar,
  hostsVisible,
}: {
  onToggleSidebar?: () => void;
  hostsVisible: boolean;
}) {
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
  const priorBrowserPage = useRef<number | null>(null);
  const [tab, setTab] = useState("files");
  const [page, setPage] = useState<PreviewPage | null>(null);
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
      <RemoteToolbar
        key={host?.id ?? "none"}
        host={host}
        checkout={checkout}
        hostCheckouts={hostCheckouts}
        onToggleSidebar={onToggleSidebar}
        hostsVisible={hostsVisible}
        onSelectionChange={() => setPage(null)}
      />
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
      {host ? (
        <>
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
                  {checkout && (
                    <>
                      <TabsTrigger value="files">
                        <FolderSimpleIcon aria-hidden="true" />
                        {copy.files}
                      </TabsTrigger>
                      <TabsTrigger value="git">
                        <GitBranchIcon aria-hidden="true" />
                        {copy.git}
                      </TabsTrigger>
                      <TabsTrigger value="terminal">
                        <TerminalWindowIcon aria-hidden="true" />
                        {copy.terminal}
                      </TabsTrigger>
                    </>
                  )}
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
