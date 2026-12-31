import { useRemoteStore } from "@/remote/remote-ipc";

/** The registered machine an SSH worktree is on. */
export async function hostOfWorktree(worktree: string) {
  if (!useRemoteStore.getState().checkouts.length)
    await useRemoteStore.getState().load();
  const { checkouts, hosts } = useRemoteStore.getState();
  const checkout = checkouts.find(
    (item) => `lynx-ssh://${item.id}` === worktree,
  );
  return hosts.find((host) => host.id === checkout?.hostId);
}

/** Whether the worktree's machine is connected, trying to connect when asked to. */
export async function isMachineConnected(worktree: string, reconnect = false) {
  const host = await hostOfWorktree(worktree);
  // An unknown worktree is the backend's to refuse.
  if (!host) return true;
  if (reconnect) {
    await useRemoteStore.getState().probe(host.id);
    return useRemoteStore.getState().probes[host.id]?.phase === "reachable";
  }
  await useRemoteStore.getState().refreshHostStatus();
  return (
    useRemoteStore.getState().hosts.find((item) => item.id === host.id)
      ?.status === "connected"
  );
}
