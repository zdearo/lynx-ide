import { create } from "zustand";

import { errorMessage } from "@/lib/error-message";
import {
  type Checkout,
  type Host,
  type Preview,
  type RemoteApi,
} from "@/remote/remote-contract";

type Sparse<T> = Record<string, T | undefined>;

type Resource<T> =
  | { phase: "loading"; data?: T }
  | { phase: "ready"; data: T }
  | { phase: "error"; error: string; data?: T };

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
  probes: Sparse<HostProbe>;
  previews: Sparse<PreviewSlot>;
  previewsError: string | undefined;
  load(): Promise<void>;
  selectHost(id: string): void;
  addHost(
    label: string,
    alias: string,
    prepared?: boolean,
    directory?: string,
  ): Promise<Host>;
  setServerDirectory(id: string, directory: string): Promise<void>;
  refreshHostStatus(): Promise<void>;
  recordHostReachable(id: string): void;
  removeHost(id: string, stop?: boolean, force?: boolean): Promise<void>;
  probe(id: string): Promise<void>;
  recordCheckout(checkout: Checkout): boolean;
  startPreview(hostId: string, port: number): Promise<void>;
  stopPreview(hostId: string, port: number): Promise<void>;
  refreshPreviews(): Promise<void>;
}

export const previewKey = (hostId: string, port: number) =>
  JSON.stringify([hostId, port]);

function itemsOf<T extends { id: string }>(items: T[], item: T) {
  return items.some((existing) => existing.id === item.id)
    ? items.map((existing) => (existing.id === item.id ? item : existing))
    : [...items, item];
}

export function createRemoteStore(api: RemoteApi) {
  // Every asynchronous operation owns only the resource it started, not what is on screen later.
  let sequence = 0;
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
    let pollingHosts = false;
    const hasHost = (id: string) => get().hosts.some((host) => host.id === id);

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
      probes: {},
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
          set({ hostId: id });
        }
      },
      async addHost(label, alias, prepared = false, directory) {
        const host = directory
          ? await api.saveHost(label, alias, directory)
          : await api.saveHost(label, alias);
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
        return host;
      },
      async setServerDirectory(id, directory) {
        const host = get().hosts.find((item) => item.id === id);
        if (!host) return;
        const saved = await api.saveHost(host.label, host.alias, directory, id);
        start("hosts");
        if (!hasHost(id)) return;
        start("probe", id);
        set((s) => {
          const hosts = itemsOf(s.hosts, saved);
          return {
            hosts,
            hostList: { phase: "ready", data: hosts },
            probes: { ...s.probes, [id]: undefined },
          };
        });
      },
      async refreshHostStatus() {
        if (pollingHosts) return;
        pollingHosts = true;
        const started = sequence;
        try {
          const current = await api.hosts();
          set((s) => {
            const hosts = s.hosts.map((host) => {
              const next = current.find((entry) => entry.id === host.id);
              if (
                !next ||
                next.serverDirectory !== host.serverDirectory ||
                (next.status === host.status &&
                  next.connectionDetail === host.connectionDetail)
              ) {
                return host;
              }
              return {
                ...host,
                status: next.status,
                connectionDetail: next.connectionDetail,
              };
            });
            if (
              (requests.get(JSON.stringify(["hosts", ""])) ?? 0) > started ||
              hosts.every((host, index) => host === s.hosts[index])
            )
              return s;
            const hostList =
              s.hostList?.phase === "ready"
                ? { phase: "ready" as const, data: hosts }
                : s.hostList;
            return { hosts, hostList };
          });
        } catch {
          // Keep the last snapshot if a status poll fails.
        } finally {
          pollingHosts = false;
        }
      },
      recordHostReachable(id) {
        if (!hasHost(id)) return;
        start("probe", id);
        set((s) => ({ probes: { ...s.probes, [id]: { phase: "reachable" } } }));
      },
      async removeHost(id, stop = false, force = false) {
        if (!hasHost(id)) return;
        await api.removeHost(id, stop, force);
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
        } finally {
          void get().refreshHostStatus();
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
