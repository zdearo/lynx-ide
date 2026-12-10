import { commands } from "@/bindings";
import { createRemoteProjectState } from "@/remote/remote-project-state";
import { unwrapRemote } from "@/remote/remote-result";
import { useRemoteStore } from "@/remote/remote-ipc";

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
    }
  },
  (entry) => useRemoteStore.getState().recordCheckout(entry),
);
