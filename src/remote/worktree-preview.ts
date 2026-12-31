import { commands } from "@/bindings";
import { useBrowserReveal } from "@/browser/hub/browser-reveal";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import { unwrap } from "@/lib/ipc-result";
import { unwrapRemote } from "@/remote/remote-result";
import { browserRegistryCopy } from "@/ui-copy/browser-registry";

interface PreviewTab {
  instanceId: string;
  tabId: string;
}

/** The registry tab of one live page, only inside a workspace instance of `ownerPath`. */
function findPreviewTab(pageId: number, ownerPath: string): PreviewTab | null {
  const store = useBrowserRegistry.getState();
  for (const instance of store.instances) {
    if (
      instance.owner.kind !== "workspace" ||
      instance.owner.worktreePath !== ownerPath
    ) {
      continue;
    }
    const tab = instance.tabs.find((candidate) => candidate.page === pageId);
    if (tab !== undefined) return { instanceId: instance.id, tabId: tab.id };
  }
  for (const tabState of Object.values(store.states)) {
    if (
      tabState.page !== pageId ||
      tabState.owner.kind !== "workspace" ||
      tabState.owner.worktreePath !== ownerPath
    ) {
      continue;
    }
    const instance = store.instances.find(
      (entry) =>
        entry.id === tabState.instanceId &&
        entry.owner.kind === "workspace" &&
        entry.owner.worktreePath === ownerPath &&
        entry.tabs.some((tab) => tab.id === tabState.tabId),
    );
    if (instance !== undefined) {
      return { instanceId: instance.id, tabId: tabState.tabId };
    }
  }
  return null;
}

/** Forwards a worktree's port through the host connection and shows it as its page. */
export async function openWorktreePreview(path: string, port: number) {
  const page = await unwrapRemote(
    commands.remoteWorktreePreviewOpen(path, port),
  );
  const ownerPath =
    page.owner.kind === "workspace" ? page.owner.worktreePath : null;
  if (ownerPath === null)
    throw new Error(browserRegistryCopy.browserRegistry.tabNotFound);
  let target = findPreviewTab(page.id, ownerPath);
  if (target === null) {
    await useBrowserRegistry.getState().loadSnapshot();
    target = findPreviewTab(page.id, ownerPath);
  }
  if (target === null)
    throw new Error(browserRegistryCopy.browserRegistry.tabNotFound);
  const store = useBrowserRegistry.getState();
  const instance = store.instances.find(
    (entry) => entry.id === target.instanceId,
  );
  const tabState = store.states[target.tabId];
  const needsSelect =
    instance?.selectedTabId !== target.tabId ||
    tabState === undefined ||
    !tabState.open ||
    tabState.page !== page.id;
  if (needsSelect) {
    const opened = await unwrap(commands.browserTabOpen(target.tabId, false));
    useBrowserRegistry.getState().applyTabState(opened);
  }
  useBrowserReveal
    .getState()
    .reveal(ownerPath, target.instanceId, target.tabId);
}
