import { create } from "zustand";

import { errorMessage } from "@/lib/error-message";
import type { Checkout } from "@/remote/remote-contract";

export type RemoteProjectRequest =
  | { kind: "import"; hostId: string; path: string; scopeId: string | null }
  | { kind: "clone"; hostId: string; url: string; scopeId: string | null }
  | {
      kind: "worktree";
      hostId: string;
      repoId: string;
      name: string;
      base: string;
    };

export interface RemoteProjectTask {
  id: number;
  request: RemoteProjectRequest;
  status: "preparing" | "failed";
  error?: string;
}

export function createRemoteProjectState(
  run: (request: RemoteProjectRequest) => Promise<Checkout>,
  record: (entry: Checkout) => boolean,
) {
  let nextId = 0;
  return create<{
    selectedId: string | null;
    tasks: RemoteProjectTask[];
    select(id: string | null): void;
    start(request: RemoteProjectRequest): void;
    retry(id: number): void;
    dismiss(id: number): void;
  }>((set, get) => {
    const start = (request: RemoteProjectRequest) => {
      const key = projectRequestKey(request);
      if (
        get().tasks.some(
          (task) =>
            task.status === "preparing" &&
            projectRequestKey(task.request) === key,
        )
      )
        return;
      const id = ++nextId;
      set((state) => ({
        tasks: [
          ...state.tasks.filter(
            (task) => projectRequestKey(task.request) !== key,
          ),
          { id, request, status: "preparing" },
        ],
      }));
      // The dialog/navigation has no ownership of this job. In particular, a
      // result must never steal selection from the project the person opened next.
      void Promise.resolve()
        .then(() => run(request))
        .then((entry) => {
          if (entry.hostId !== request.hostId || !record(entry)) {
            throw new Error("This host is no longer registered in Lynx.");
          }
          set((state) => ({
            tasks: state.tasks.filter((task) => task.id !== id),
          }));
        })
        .catch((failure: unknown) => {
          set((state) => ({
            tasks: state.tasks.map((task) =>
              task.id === id
                ? { ...task, status: "failed", error: errorMessage(failure) }
                : task,
            ),
          }));
        });
    };
    return {
      selectedId: null,
      tasks: [],
      select: (selectedId) => set({ selectedId }),
      start,
      retry(id) {
        const task = get().tasks.find(
          (item) => item.id === id && item.status === "failed",
        );
        if (task) start(task.request);
      },
      dismiss(id) {
        set((state) => ({
          tasks: state.tasks.filter(
            (task) => task.id !== id || task.status !== "failed",
          ),
        }));
      },
    };
  });
}

function projectRequestKey(request: RemoteProjectRequest) {
  switch (request.kind) {
    case "worktree":
      return JSON.stringify([
        request.kind,
        request.hostId,
        request.repoId,
        request.name,
      ]);
    case "clone":
      return JSON.stringify([request.kind, request.hostId, request.url]);
    case "import":
      return JSON.stringify([request.kind, request.hostId, request.path]);
  }
}

export function remoteProjectName(entry: Checkout) {
  return (
    entry.displayName ??
    (entry.linkedRepoId && entry.checkout.branch
      ? entry.checkout.branch
      : (entry.checkout.path.split("/").filter(Boolean).at(-1) ??
        entry.checkout.path))
  );
}

export function remoteTaskName(task: RemoteProjectTask) {
  const request = task.request;
  if (request.kind === "worktree") return request.name;
  const input = request.kind === "clone" ? request.url : request.path;
  return (
    input
      .split(/[?#]/, 1)[0]
      .split("/")
      .filter(Boolean)
      .at(-1)
      ?.replace(/\.git$/, "") ?? "Repository"
  );
}

export function remoteProjectMatches(entry: Checkout, query: string) {
  const needle = query.trim().toLowerCase();
  return (
    remoteProjectName(entry).toLowerCase().includes(needle) ||
    entry.checkout.path.toLowerCase().includes(needle) ||
    (entry.checkout.branch?.toLowerCase().includes(needle) ?? false)
  );
}

export function remoteTaskMatches(task: RemoteProjectTask, query: string) {
  return remoteTaskName(task)
    .toLowerCase()
    .includes(query.trim().toLowerCase());
}
