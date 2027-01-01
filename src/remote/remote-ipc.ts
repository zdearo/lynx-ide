import { commands } from "@/bindings";
import { unwrapRemote } from "@/remote/remote-result";
import { type RemoteApi } from "@/remote/remote-contract";
import { createRemoteStore } from "@/remote/remote-store";
import { forgetSidebarIcon } from "@/sidebar-icons/sidebar-icon-store";

const api: RemoteApi = {
  hosts: () => unwrapRemote(commands.remoteHosts()),
  saveHost: (label, alias, directory, id) =>
    unwrapRemote(
      commands.remoteHostSave(id ?? null, label, alias, directory || null),
    ),
  async removeHost(id, stop, force) {
    const removed = await unwrapRemote(
      commands.remoteHostRemove(id, stop, force),
    );
    if (removed) forgetSidebarIcon("host", id);
    return removed;
  },
  probeHost: (id) => unwrapRemote(commands.remoteHostProbe(id)),
  checkouts: () => unwrapRemote(commands.remoteCheckouts()),
  startPreview: (id, port) =>
    unwrapRemote(commands.remotePreviewStart(id, port)),
  previews: () => unwrapRemote(commands.remotePreviews()),
  stopPreview: (id) => unwrapRemote(commands.remotePreviewStop(id)),
};

export const useRemoteStore = createRemoteStore(api);
