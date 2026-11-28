import { useEffect } from "react";

import { commands, events } from "@/bindings";
import { BrowserView } from "@/browser/BrowserView";
import { useBrowserStore } from "@/browser/browser-store";
import { browserWindowPage } from "@/browser/browser-window";
import { TooltipProvider } from "@/components/ui/tooltip";
import { Toaster } from "@/components/ui/sonner";

/** What the window of one tab shows: the browser, and nothing else of the app. */
export function DetachedBrowserApp() {
  const page = browserWindowPage();

  useEffect(() => {
    if (page === null) return;
    // The backend reports every page; this window only applies the one it shows.
    const unlisten = events.browserStateChanged.listen(({ payload }) => {
      if (payload.state.page === page) {
        useBrowserStore.getState().apply(payload.state);
      }
    });
    const unlistenAgent = events.browserAgentActivity.listen(({ payload }) => {
      useBrowserStore
        .getState()
        .noteAgentAction(payload.page, payload.agent, payload.summary);
    });
    const unlistenReleased = events.browserAgentReleased.listen(() => {
      useBrowserStore.getState().releaseAgent();
    });
    // The toolbar marks the tab the agents use, which the list of pages says.
    const unlistenPages = events.browserPagesChanged.listen(({ payload }) => {
      useBrowserStore.getState().applyPages(payload.pages);
    });
    // Whoever holds this tab is shown here too, so the toolbar offers the right action.
    const unlistenControl = events.browserControlChanged.listen(
      ({ payload }) => {
        useBrowserStore.getState().applyControl(payload.page, payload.holder);
      },
    );
    void useBrowserStore.getState().loadPages();
    // The state may have changed before this window was listening.
    void commands.browserPageState(page).then((result) => {
      if (result.status === "ok") useBrowserStore.getState().apply(result.data);
    });
    return () => {
      void unlisten.then((stop) => stop());
      void unlistenAgent.then((stop) => stop());
      void unlistenReleased.then((stop) => stop());
      void unlistenPages.then((stop) => stop());
      void unlistenControl.then((stop) => stop());
    };
  }, [page]);

  return (
    <TooltipProvider delayDuration={400}>
      <div className="relative h-full bg-background text-foreground">
        <BrowserView />
      </div>
      <Toaster />
    </TooltipProvider>
  );
}
