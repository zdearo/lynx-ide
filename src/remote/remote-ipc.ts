import { commands } from "@/bindings";
import { unwrapRemote } from "@/remote/remote-result";
import { RemoteFileConflict, type RemoteApi } from "@/remote/remote-contract";
import { createRemoteStore } from "@/remote/remote-store";
import { forgetSidebarIcon } from "@/sidebar-icons/sidebar-icon-store";

const api: RemoteApi = {
  hosts: () => unwrapRemote(commands.remoteHosts()),
  saveHost: (label, alias) =>
    unwrapRemote(commands.remoteHostSave(null, label, alias)),
  async removeHost(id) {
    const removed = await unwrapRemote(commands.remoteHostRemove(id));
    if (removed) forgetSidebarIcon("host", id);
    return removed;
  },
  probeHost: (id) => unwrapRemote(commands.remoteHostProbe(id)),
  checkouts: () => unwrapRemote(commands.remoteCheckouts()),
  openCheckout: (hostId, path) =>
    unwrapRemote(commands.remoteCheckoutOpen(hostId, path)),
  forgetCheckout: (id) => unwrapRemote(commands.remoteCheckoutRemove(id)),
  files: (id, path) => unwrapRemote(commands.remoteFiles(id, path)),
  read: (id, path) => unwrapRemote(commands.remoteRead(id, path)),
  async save(id, path, revision, text) {
    try {
      return await unwrapRemote(commands.remoteSave(id, path, revision, text));
    } catch (error) {
      if (
        error instanceof Error &&
        error.message ===
          "File changed on the remote host. Reload it before saving."
      ) {
        throw new RemoteFileConflict(error.message);
      }
      throw error;
    }
  },
  git: (id) => unwrapRemote(commands.remoteGitStatus(id)),
  diff: (id, path, staged) =>
    unwrapRemote(commands.remoteGitDiff(id, path, staged)),
  worktrees: (id) => unwrapRemote(commands.remoteWorktrees(id)),
  createWorktree: (id, path, branch) =>
    unwrapRemote(commands.remoteCreateWorktree(id, path, branch)),
  startPreview: (id, port) =>
    unwrapRemote(commands.remotePreviewStart(id, port)),
  previews: () => unwrapRemote(commands.remotePreviews()),
  stopPreview: (id) => unwrapRemote(commands.remotePreviewStop(id)),
};

export const useRemoteStore = createRemoteStore(api);
