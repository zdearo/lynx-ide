import { create } from "zustand";

import { errorMessage } from "@/lib/error-message";
import {
  RemoteFileConflict,
  type Checkout,
  type FileEntry,
  type FileVersion,
  type GitFile,
  type Host,
  type Preview,
  type RemoteApi,
  type Worktree,
} from "@/remote/remote-contract";

type Sparse<T> = Record<string, T | undefined>;

type Resource<T> =
  | { phase: "loading"; data?: T }
  | { phase: "ready"; data: T }
  | { phase: "error"; error: string; data?: T };

interface Selection {
  directory: string;
  file: string | null;
}

export interface RemoteDocument {
  current: FileVersion;
  text: string;
  editorRevision: number;
  saving: boolean;
  error?: string;
  conflict?: Resource<FileVersion> | "unread";
}

interface HostProbe {
  phase: "checking" | "reachable" | "offline";
  detail?: string;
}

export interface PreviewSlot {
  hostId: string;
  port: number;
  phase:
    | "starting"
    | "stopping"
    | "ready"
    | "connecting"
    | "disconnected"
    | "failed";
  tunnel?: Preview;
  error?: string;
}

interface RemoteState {
  hosts: Host[];
  hostList: Resource<Host[]> | undefined;
  checkoutList: Resource<Checkout[]> | undefined;
  checkouts: Checkout[];
  hostId: string | null;
  checkoutByHost: Sparse<string>;
  probes: Sparse<HostProbe>;
  selection: Sparse<Selection>;
  files: Sparse<Resource<FileEntry[]>>;
  documents: Sparse<Resource<RemoteDocument>>;
  git: Sparse<Resource<GitFile[]>>;
  worktrees: Sparse<Resource<Worktree[]>>;
  diffs: Sparse<Resource<string>>;
  previews: Sparse<PreviewSlot>;
  previewsError: string | undefined;
  load(): Promise<void>;
  selectHost(id: string): void;
  addHost(label: string, alias: string, prepared?: boolean): Promise<void>;
  recordHostReachable(id: string): void;
  removeHost(id: string): Promise<void>;
  probe(id: string): Promise<void>;
  recordCheckout(checkout: Checkout): boolean;
  selectCheckout(id: string): void;
  openCheckout(hostId: string, path: string): Promise<void>;
  forgetCheckout(id: string): Promise<void>;
  listDirectory(id: string, directory: string): Promise<void>;
  openFile(id: string, path: string): Promise<void>;
  reloadFile(id: string, path: string): Promise<void>;
  typeFile(id: string, path: string, text: string): void;
  saveFile(id: string, path: string, text: string): Promise<void>;
  compareFile(id: string, path: string): Promise<void>;
  discardDraft(id: string, path: string): void;
  refreshGit(id: string): Promise<void>;
  createWorktree(id: string, path: string, branch: string): Promise<void>;
  loadDiff(id: string, path: string | null, staged: boolean): Promise<void>;
  startPreview(hostId: string, port: number): Promise<void>;
  stopPreview(hostId: string, port: number): Promise<void>;
  refreshPreviews(): Promise<void>;
}

export const documentId = (checkoutId: string, path: string) =>
  JSON.stringify(["remote", checkoutId, path]);
export const directoryKey = (checkoutId: string, directory: string) =>
  JSON.stringify([checkoutId, directory]);
export const diffKey = (id: string, path: string | null, staged: boolean) =>
  JSON.stringify([id, path, staged]);
export const previewKey = (hostId: string, port: number) =>
  JSON.stringify([hostId, port]);

const ROOT: Selection = { directory: "", file: null };

const dirty = (doc: RemoteDocument) =>
  doc.text !== doc.current.content || doc.saving;

export function checkoutHasDraft(
  documents: RemoteState["documents"],
  checkoutId: string,
) {
  const prefix = JSON.stringify(["remote", checkoutId]).slice(0, -1) + ",";
  return Object.entries(documents).some(
    ([key, entry]) =>
      key.startsWith(prefix) && entry?.data && dirty(entry.data),
  );
}

function itemsOf<T extends { id: string }>(items: T[], item: T) {
  return items.some((existing) => existing.id === item.id)
    ? items.map((existing) => (existing.id === item.id ? item : existing))
    : [...items, item];
}

export function checkoutOf(
  state: Pick<RemoteState, "checkouts" | "checkoutByHost">,
  hostId: string,
) {
  return (
    state.checkouts.find(
      (item) =>
        item.hostId === hostId && item.id === state.checkoutByHost[hostId],
    ) ?? state.checkouts.find((item) => item.hostId === hostId)
  );
}

export function createRemoteStore(api: RemoteApi) {
  // Every asynchronous operation owns only the resource it started, not what is on screen later.
  let sequence = 0;
  let navigation = 0;
  const requests = new Map<string, number>();
  const start = (area: string, key = "") => {
    const scope = JSON.stringify([area, key]);
    const ticket = ++sequence;
    requests.set(scope, ticket);
    return () => requests.get(scope) === ticket;
  };

  // A poll must not undo a start/stop issued while its response was on the wire.
  const tunnelChanges = new Map<string, number>();
  const changed = (key: string) => tunnelChanges.set(key, ++sequence);

  return create<RemoteState>((set, get) => {
    const hasHost = (id: string) => get().hosts.some((host) => host.id === id);
    const hasCheckout = (id: string) =>
      get().checkouts.some((item) => item.id === id);

    const keyForDocument = (id: string, path: string) => documentId(id, path);
    const documentOf = (key: string) => get().documents[key]?.data;
    const updateDocument = (
      key: string,
      update: (doc: RemoteDocument) => RemoteDocument,
    ) => {
      const doc = documentOf(key);
      if (doc) {
        set((s) => ({
          documents: {
            ...s.documents,
            [key]: { phase: "ready", data: update(doc) },
          },
        }));
      }
    };

    async function loadResource<
      K extends "files" | "git" | "worktrees" | "diffs",
      T extends {
        files: FileEntry[];
        git: GitFile[];
        worktrees: Worktree[];
        diffs: string;
      }[K],
    >(area: K, key: string, load: () => Promise<T>, checkoutId: string) {
      const latest = start(area, key);
      const prior = get()[area][key]?.data;
      const apply = (result: Resource<T>) =>
        set((s) => ({ [area]: { ...s[area], [key]: result } }));
      apply({ phase: "loading", data: prior as T | undefined });
      try {
        const data = await load();
        if (latest() && hasCheckout(checkoutId))
          apply({ phase: "ready", data });
      } catch (error) {
        if (latest() && hasCheckout(checkoutId)) {
          apply({
            phase: "error",
            error: errorMessage(error),
            data: prior as T | undefined,
          });
        }
      }
    }

    const setPreview = (key: string, slot: PreviewSlot | undefined) =>
      set((s) => ({ previews: { ...s.previews, [key]: slot } }));

    const slotFor = (tunnel: Preview): PreviewSlot => ({
      hostId: tunnel.hostId,
      port: tunnel.remotePort,
      phase: tunnel.state,
      tunnel,
    });

    return {
      hosts: [],
      hostList: undefined,
      checkoutList: undefined,
      checkouts: [],
      hostId: null,
      checkoutByHost: {},
      probes: {},
      selection: {},
      files: {},
      documents: {},
      git: {},
      worktrees: {},
      diffs: {},
      previews: {},
      previewsError: undefined,
      async load() {
        const hostsLatest = start("hosts");
        const checkoutsLatest = start("checkouts");
        set((s) => ({
          hostList: { phase: "loading", data: s.hosts },
          checkoutList: { phase: "loading", data: s.checkouts },
        }));
        await Promise.all([
          api.hosts().then(
            (hosts) => {
              if (hostsLatest())
                set((s) => ({
                  hosts,
                  hostId: hosts.some((h) => h.id === s.hostId)
                    ? s.hostId
                    : (hosts[0]?.id ?? null),
                  hostList: { phase: "ready", data: hosts },
                }));
            },
            (error: unknown) => {
              if (hostsLatest())
                set((s) => ({
                  hostList: {
                    phase: "error",
                    error: errorMessage(error),
                    data: s.hosts,
                  },
                }));
            },
          ),
          api.checkouts().then(
            (checkouts) => {
              if (checkoutsLatest())
                set({
                  checkouts,
                  checkoutList: { phase: "ready", data: checkouts },
                });
            },
            (error: unknown) => {
              if (checkoutsLatest())
                set((s) => ({
                  checkoutList: {
                    phase: "error",
                    error: errorMessage(error),
                    data: s.checkouts,
                  },
                }));
            },
          ),
        ]);
      },
      selectHost(id) {
        if (hasHost(id) && id !== get().hostId) {
          navigation += 1;
          set({ hostId: id });
        }
      },
      async addHost(label, alias, prepared = false) {
        const host = await api.saveHost(label, alias);
        start("hosts");
        set((s) => {
          const hosts = itemsOf(s.hosts, host);
          return {
            hosts,
            hostId: host.id,
            hostList: { phase: "ready", data: hosts },
          };
        });
        if (prepared) get().recordHostReachable(host.id);
      },
      recordHostReachable(id) {
        if (!hasHost(id)) return;
        start("probe", id);
        set((s) => ({ probes: { ...s.probes, [id]: { phase: "reachable" } } }));
      },
      async removeHost(id) {
        if (
          !hasHost(id) ||
          get().checkouts.some(
            (item) =>
              item.hostId === id && checkoutHasDraft(get().documents, item.id),
          )
        )
          return;
        await api.removeHost(id);
        start("hosts");
        start("checkouts");
        start("probe", id);
        set((s) => {
          const hosts = s.hosts.filter((h) => h.id !== id);
          const checkouts = s.checkouts.filter((item) => item.hostId !== id);
          const previews = { ...s.previews };
          for (const [key, slot] of Object.entries(previews)) {
            if (slot?.hostId === id) {
              changed(key);
              delete previews[key];
            }
          }
          return {
            hosts,
            hostId: s.hostId === id ? (hosts[0]?.id ?? null) : s.hostId,
            checkouts,
            hostList: { phase: "ready", data: hosts },
            checkoutList: { phase: "ready", data: checkouts },
            probes: { ...s.probes, [id]: undefined },
            previews,
          };
        });
      },
      async probe(id) {
        if (!hasHost(id)) return;
        const latest = start("probe", id);
        set((s) => ({ probes: { ...s.probes, [id]: { phase: "checking" } } }));
        try {
          await api.probeHost(id);
          if (latest() && hasHost(id)) {
            set((s) => ({
              probes: { ...s.probes, [id]: { phase: "reachable" } },
            }));
          }
        } catch (error) {
          if (latest() && hasHost(id)) {
            set((s) => ({
              probes: {
                ...s.probes,
                [id]: { phase: "offline", detail: errorMessage(error) },
              },
            }));
          }
        }
      },
      recordCheckout(checkout) {
        if (!hasHost(checkout.hostId)) return false;
        start("checkouts");
        set((s) => {
          const checkouts = itemsOf(s.checkouts, checkout);
          return {
            checkouts,
            checkoutList: { phase: "ready", data: checkouts },
          };
        });
        return true;
      },
      selectCheckout(id) {
        const checkout = get().checkouts.find((item) => item.id === id);
        if (checkout) {
          navigation += 1;
          start("openCheckout", checkout.hostId);
          set((s) => ({
            hostId: checkout.hostId,
            checkoutByHost: { ...s.checkoutByHost, [checkout.hostId]: id },
          }));
        }
      },
      async openCheckout(hostId, path) {
        navigation += 1;
        const latest = start("openCheckout", hostId);
        const checkout = await api.openCheckout(hostId, path);
        if (!hasHost(hostId) || checkout.hostId !== hostId) return;
        start("checkouts");
        set((s) => {
          const checkouts = itemsOf(s.checkouts, checkout);
          return {
            checkouts,
            checkoutList: { phase: "ready", data: checkouts },
            checkoutByHost: latest()
              ? { ...s.checkoutByHost, [hostId]: checkout.id }
              : s.checkoutByHost,
          };
        });
      },
      async forgetCheckout(id) {
        if (!hasCheckout(id) || checkoutHasDraft(get().documents, id)) return;
        await api.forgetCheckout(id);
        start("checkouts");
        set((s) => {
          const checkouts = s.checkouts.filter((item) => item.id !== id);
          return {
            checkouts,
            checkoutList: { phase: "ready", data: checkouts },
          };
        });
      },
      async listDirectory(id, directory) {
        if (!hasCheckout(id)) return;
        set((s) => ({
          selection: {
            ...s.selection,
            [id]: { ...(s.selection[id] ?? ROOT), directory },
          },
        }));
        const key = directoryKey(id, directory);
        await loadResource("files", key, () => api.files(id, directory), id);
      },
      async openFile(id, path) {
        if (!hasCheckout(id)) return;
        const key = keyForDocument(id, path);
        set((s) => ({
          selection: {
            ...s.selection,
            [id]: { ...(s.selection[id] ?? ROOT), file: path },
          },
        }));
        const entry = get().documents[key];
        if (entry?.phase === "ready" || entry?.phase === "loading") return;
        const latest = start("read", key);
        const setFile = (value: Resource<RemoteDocument>) =>
          set((s) => ({ documents: { ...s.documents, [key]: value } }));
        setFile({ phase: "loading" });
        try {
          const current = await api.read(id, path);
          if (latest() && hasCheckout(id)) {
            setFile({
              phase: "ready",
              data: {
                current,
                text: current.content,
                editorRevision: ++sequence,
                saving: false,
              },
            });
          }
        } catch (error) {
          if (latest() && hasCheckout(id))
            setFile({ phase: "error", error: errorMessage(error) });
        }
      },
      async reloadFile(id, path) {
        if (!hasCheckout(id)) return;
        const key = keyForDocument(id, path);
        const doc = documentOf(key);
        if (!doc || dirty(doc) || doc.conflict) return;
        const latest = start("reload", key);
        const stillClean = () => {
          const now = documentOf(key);
          return (
            latest() &&
            hasCheckout(id) &&
            now &&
            !dirty(now) &&
            !now.conflict &&
            now.current.revision === doc.current.revision
          );
        };
        try {
          const current = await api.read(id, path);
          if (!stillClean()) return;
          updateDocument(key, (now) => ({
            ...now,
            current,
            text: current.content,
            editorRevision:
              current.revision === now.current.revision
                ? now.editorRevision
                : ++sequence,
            error: undefined,
          }));
        } catch (error) {
          if (stillClean())
            updateDocument(key, (now) => ({
              ...now,
              error: errorMessage(error),
            }));
        }
      },
      typeFile(id, path, text) {
        const key = keyForDocument(id, path);
        if (documentOf(key)?.text !== text)
          updateDocument(key, (doc) => ({ ...doc, text }));
      },
      async saveFile(id, path, text) {
        if (!hasCheckout(id)) return;
        const key = keyForDocument(id, path);
        const doc = documentOf(key);
        if (!doc || doc.saving || doc.conflict || text === doc.current.content)
          return;
        updateDocument(key, (current) => ({
          ...current,
          text,
          saving: true,
          error: undefined,
        }));
        try {
          const current = await api.save(id, path, doc.current.revision, text);
          if (hasCheckout(id)) {
            // Keep edits made while this write was in flight.
            updateDocument(key, (draft) => ({
              ...draft,
              current,
              saving: false,
            }));
          }
        } catch (error) {
          if (!hasCheckout(id)) return;
          updateDocument(key, (draft) => ({
            ...draft,
            saving: false,
            error: errorMessage(error),
            conflict:
              error instanceof RemoteFileConflict ? "unread" : undefined,
          }));
        }
      },
      async compareFile(id, path) {
        if (!hasCheckout(id)) return;
        const key = keyForDocument(id, path);
        if (!documentOf(key)?.conflict) return;
        const latest = start("compare", key);
        updateDocument(key, (doc) => ({
          ...doc,
          conflict: { phase: "loading" },
        }));
        try {
          const data = await api.read(id, path);
          if (latest() && hasCheckout(id)) {
            updateDocument(key, (doc) => ({
              ...doc,
              conflict: { phase: "ready", data },
            }));
          }
        } catch (error) {
          if (latest() && hasCheckout(id)) {
            updateDocument(key, (doc) => ({
              ...doc,
              conflict: { phase: "error", error: errorMessage(error) },
            }));
          }
        }
      },
      discardDraft(id, path) {
        const key = keyForDocument(id, path);
        const conflict = documentOf(key)?.conflict;
        if (!conflict || conflict === "unread" || conflict.phase !== "ready")
          return;
        const current = conflict.data;
        start("compare", key);
        updateDocument(key, () => ({
          current,
          text: current.content,
          editorRevision: ++sequence,
          saving: false,
        }));
      },
      async refreshGit(id) {
        if (!hasCheckout(id)) return;
        await Promise.all([
          loadResource("git", id, () => api.git(id), id),
          loadResource("worktrees", id, () => api.worktrees(id), id),
        ]);
      },
      async createWorktree(id, path, branch) {
        const origin = get().checkouts.find((item) => item.id === id);
        if (!origin) return;
        const atNavigation = navigation;
        const latest = start("createWorktree", id);
        const workspace = await api.createWorktree(id, path, branch);
        if (!hasHost(origin.hostId) || workspace.hostId !== origin.hostId)
          return;
        start("checkouts");
        set((s) => {
          const checkouts = itemsOf(s.checkouts, workspace);
          const stillHere =
            latest() &&
            atNavigation === navigation &&
            s.hostId === origin.hostId &&
            checkoutOf(s, origin.hostId)?.id === id;
          return {
            checkouts,
            checkoutList: { phase: "ready", data: checkouts },
            checkoutByHost: stillHere
              ? { ...s.checkoutByHost, [origin.hostId]: workspace.id }
              : s.checkoutByHost,
          };
        });
      },
      loadDiff(id, path, staged) {
        return loadResource(
          "diffs",
          diffKey(id, path, staged),
          () => api.diff(id, path, staged),
          id,
        );
      },
      async startPreview(hostId, port) {
        if (
          !hasHost(hostId) ||
          !Number.isInteger(port) ||
          port < 1 ||
          port > 65535
        )
          return;
        const key = previewKey(hostId, port);
        const before = get().previews[key];
        // Reconnecting keeps the existing tunnel ID and browser origin.
        if (
          before &&
          before.phase !== "failed" &&
          before.phase !== "disconnected"
        )
          return;
        const latest = start("preview", key);
        changed(key);
        setPreview(key, {
          hostId,
          port,
          phase: "starting",
          tunnel: before?.tunnel,
        });
        try {
          const tunnel = await api.startPreview(hostId, port);
          const slot = get().previews[key];
          if (!latest() || !hasHost(hostId) || slot?.phase === "stopping") {
            // Close only the ID which belonged to this start, never by port or selected host.
            try {
              await api.stopPreview(tunnel.id);
              if (latest() && hasHost(hostId)) setPreview(key, undefined);
            } catch (error) {
              if (latest() && hasHost(hostId))
                setPreview(key, {
                  ...slotFor(tunnel),
                  error: errorMessage(error),
                });
            }
          } else {
            setPreview(key, slotFor(tunnel));
          }
        } catch (error) {
          if (latest() && hasHost(hostId)) {
            const stopping = get().previews[key]?.phase === "stopping";
            if (stopping && before?.tunnel) {
              // This retry failed before returning its transport. The
              // existing reservation still belongs to the pending close.
              try {
                await api.stopPreview(before.tunnel.id);
              } catch (closeError) {
                if (latest() && hasHost(hostId)) {
                  setPreview(key, {
                    ...before,
                    error: errorMessage(closeError),
                  });
                }
                return;
              }
              if (!latest() || !hasHost(hostId)) return;
            }
            setPreview(
              key,
              stopping
                ? undefined
                : {
                    hostId,
                    port,
                    phase: before?.tunnel ? "disconnected" : "failed",
                    tunnel: before?.tunnel,
                    error: errorMessage(error),
                  },
            );
          }
        } finally {
          changed(key);
        }
      },
      async stopPreview(hostId, port) {
        const key = previewKey(hostId, port);
        const slot = get().previews[key];
        if (!slot || slot.phase === "stopping") return;
        changed(key);
        if (slot.phase === "starting") {
          setPreview(key, { ...slot, phase: "stopping" });
          return;
        }
        if (!slot.tunnel) {
          setPreview(key, undefined);
          return;
        }
        const latest = start("preview", key);
        setPreview(key, { ...slot, phase: "stopping", error: undefined });
        try {
          await api.stopPreview(slot.tunnel.id);
          if (latest()) setPreview(key, undefined);
        } catch (error) {
          if (latest())
            setPreview(key, { ...slot, error: errorMessage(error) });
        } finally {
          changed(key);
        }
      },
      async refreshPreviews() {
        const latest = start("previews");
        const before = sequence;
        try {
          const list = await api.previews();
          if (!latest()) return;
          const known = new Set<string>();
          const previews = { ...get().previews };
          for (const tunnel of list) {
            if (!hasHost(tunnel.hostId)) continue;
            const key = previewKey(tunnel.hostId, tunnel.remotePort);
            known.add(key);
            const existing = previews[key];
            if (
              (tunnelChanges.get(key) ?? 0) > before ||
              existing?.phase === "starting" ||
              existing?.phase === "stopping"
            )
              continue;
            const previous = existing?.tunnel;
            if (
              previous?.id === tunnel.id &&
              existing?.phase === tunnel.state &&
              previous.detail === tunnel.detail &&
              previous.localPort === tunnel.localPort &&
              previous.url === tunnel.url
            )
              continue;
            previews[key] = {
              ...slotFor(tunnel),
              error: previous?.id === tunnel.id ? existing?.error : undefined,
            };
          }
          for (const [key, slot] of Object.entries(previews)) {
            if (
              slot?.tunnel &&
              slot.phase !== "stopping" &&
              !known.has(key) &&
              (tunnelChanges.get(key) ?? 0) <= before
            ) {
              // The backend may have stopped a tunnel before the workbench was opened again.
              previews[key] = {
                hostId: slot.hostId,
                port: slot.port,
                phase: "disconnected",
              };
            }
          }
          set({ previews, previewsError: undefined });
        } catch (error) {
          if (latest()) set({ previewsError: errorMessage(error) });
        }
      },
    };
  });
}
