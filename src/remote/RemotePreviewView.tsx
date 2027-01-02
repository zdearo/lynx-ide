import { useEffect } from "react";
import { create } from "zustand";

import { commands } from "@/bindings";
import { BrowserView } from "@/browser/BrowserView";
import { useBrowserStore } from "@/browser/browser-store";
import { unwrap } from "@/lib/ipc-result";
import { useNavigationStore } from "@/navigation/navigation-store";
import type { PreviewPage } from "@/remote/RemotePreviewPane";
import { useRemoteStore } from "@/remote/remote-ipc";
import { previewKey } from "@/remote/remote-store";

const PREVIEW_REFRESH_MS = 2200;

/** The forwarded port on screen, and the browser page it replaced. */
export const usePreviewPage = create<{
  page: PreviewPage | null;
  prior: number | null;
  remember(): void;
}>((set, get) => ({
  page: null,
  prior: null,
  remember() {
    const browser = useBrowserStore.getState();
    if (get().prior === null && browser.open)
      set({ prior: browser.state.page });
  },
}));

// Leaving the view puts back the browser page the preview replaced.
useNavigationStore.subscribe(({ activeView }, { activeView: before }) => {
  if (before !== "preview" || activeView === "preview") return;
  const { prior } = usePreviewPage.getState();
  usePreviewPage.setState({ page: null, prior: null });
  const browser = useBrowserStore.getState();
  if (prior === null || !browser.open || browser.state.page === prior) return;
  void unwrap(commands.browserPageShow(prior)).then(
    (state) => useBrowserStore.getState().apply(state),
    () => {},
  );
});

/** Keeps host and preview state fresh while something shows it. */
export function useRemotePolling() {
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
    return () => window.clearInterval(timer);
  }, []);
}

/** A port forwarded from Settings > Machines, shown in the window. */
export function RemotePreviewView() {
  const page = usePreviewPage((s) => s.page);
  const displayed = useBrowserStore((s) => s.state.page);
  const tunnel = useRemoteStore((s) =>
    page ? s.previews[previewKey(page.hostId, page.port)] : undefined,
  );
  useRemotePolling();

  const showing =
    !!page &&
    page.pageId === displayed &&
    tunnel?.tunnel?.id === page.tunnelId &&
    tunnel.phase !== "stopping";

  const leave = () => {
    useNavigationStore.setState({ activeView: "projects" });
    useNavigationStore.getState().openSettings("machines");
  };

  // A tunnel closed elsewhere leaves nothing to show.
  const gone = !!page && tunnel?.phase === "stopping";
  useEffect(() => {
    if (gone) useNavigationStore.setState({ activeView: "projects" });
  }, [gone]);

  if (!showing || !page) return null;
  // The page keeps its path across a reconnect; the tunnel resumes without a reload.
  const reconnecting =
    tunnel.phase === "starting" || tunnel.phase === "connecting";
  return (
    <main className="relative min-h-0 min-w-0 flex-1">
      <BrowserView
        previewOnly
        onReturn={leave}
        previewRecovery={
          tunnel.phase === "ready"
            ? undefined
            : {
                reconnecting,
                detail: reconnecting
                  ? undefined
                  : (tunnel.error ?? tunnel.tunnel?.detail ?? undefined),
                reconnect: () =>
                  void useRemoteStore
                    .getState()
                    .startPreview(page.hostId, page.port),
              }
        }
      />
    </main>
  );
}
