import { commands } from "@/bindings";
import { createRemoteProjectState } from "@/remote/remote-project-state";
import { unwrapRemote } from "@/remote/remote-result";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useWorkspaceStore } from "@/workspace/workspace-store";

export const useRemoteProjectState = createRemoteProjectState(
  (request) => {
    const host = request.hostId;
    switch (request.kind) {
      case "worktree":
        return unwrapRemote(
          commands.remoteCreateProjectWorktree(
            request.repoId,
            host,
            request.base,
            request.name,
          ),
        );
      case "import":
        return unwrapRemote(
          commands.remoteProjectImport(host, request.path, request.scopeId),
        );
      case "clone":
        return unwrapRemote(
          commands.remoteProjectClone(host, request.url, request.scopeId),
        );
      case "create":
        return unwrapRemote(
          commands.remoteProjectCreate(
            host,
            request.parent,
            request.name,
            request.scopeId,
          ),
        );
    }
  },
  async (entry, request) => {
    if (!useRemoteStore.getState().recordCheckout(entry)) return false;
    const workspaces = useWorkspaceStore.getState();
    if (request.kind === "worktree") {
      await workspaces.refreshWorktrees(request.repoId);
    } else {
      await workspaces.refreshStructure();
      await workspaces.refreshAll();
    }
    // Like on this computer: what was just added or created is what is open.
    useWorkspaceStore.getState().selectWorktree(`lynx-ssh://${entry.id}`);
    return true;
  },
);
