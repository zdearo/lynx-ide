import { AndroidLogoIcon, CircleNotchIcon } from "@phosphor-icons/react";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type FormEvent,
} from "react";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import type { EmulatorDevice } from "@/emulator/emulator-api";
import {
  useEmulatorStore,
  useWorktreeEmulatorSessions,
} from "@/emulator/emulator-store";
import { addEmulatorForWorktree } from "@/emulator/team-emulator";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { emulatorCopy } from "@/ui-copy/emulator";

const text = emulatorCopy.emulator.dialog;
const nodeText = emulatorCopy.emulator.node;

interface PendingRegistry {
  byWorktree: Map<string, ReadonlySet<string>>;
  listeners: Set<() => void>;
}

const EMPTY_PENDING: ReadonlySet<string> = new Set();

function pendingRegistry(): PendingRegistry {
  const scope = globalThis as typeof globalThis & {
    __lynxEmulatorPendingStarts?: PendingRegistry;
  };
  const existing = scope.__lynxEmulatorPendingStarts;
  if (existing) return existing;
  const created: PendingRegistry = {
    byWorktree: new Map(),
    listeners: new Set(),
  };
  scope.__lynxEmulatorPendingStarts = created;
  return created;
}

function pendingForWorktree(worktree: string): ReadonlySet<string> {
  return pendingRegistry().byWorktree.get(worktree) ?? EMPTY_PENDING;
}

function subscribePending(listener: () => void): () => void {
  const registry = pendingRegistry();
  registry.listeners.add(listener);
  return () => {
    registry.listeners.delete(listener);
  };
}

function setDevicePending(
  worktree: string,
  deviceId: string,
  pending: boolean,
): void {
  const registry = pendingRegistry();
  const previous = registry.byWorktree.get(worktree) ?? EMPTY_PENDING;
  if (previous.has(deviceId) === pending) return;
  const next = new Set(previous);
  if (pending) next.add(deviceId);
  else next.delete(deviceId);
  if (next.size === 0) registry.byWorktree.delete(worktree);
  else registry.byWorktree.set(worktree, next);
  for (const listener of [...registry.listeners]) listener();
}

function usePendingDeviceIds(worktree: string): ReadonlySet<string> {
  return useSyncExternalStore(
    subscribePending,
    () => pendingForWorktree(worktree),
    () => EMPTY_PENDING,
  );
}

function deviceMeta(device: EmulatorDevice): string {
  const parts: string[] = [];
  if (device.osVersion) parts.push(`${text.android} ${device.osVersion}`);
  if (device.apiLevel) parts.push(text.api(device.apiLevel));
  if (parts.length > 0) return parts.join(" · ");
  if (device.detail === "avd") return text.kind.avd;
  if (device.detail === "emulator") return text.kind.emulator;
  if (device.detail === "device") return text.kind.device;
  return text.android;
}

function deviceStateLabel(device: EmulatorDevice): string {
  if (device.state === "booted") return text.state.booted;
  if (device.state === "booting") return text.state.booting;
  if (device.state === "shutdown") return text.state.shutdown;
  return text.state.unknown;
}

function groupsOf(devices: readonly EmulatorDevice[]) {
  const running: EmulatorDevice[] = [];
  const available: EmulatorDevice[] = [];
  const unavailable: EmulatorDevice[] = [];
  for (const device of devices) {
    if (!device.isAvailable) unavailable.push(device);
    else if (device.state === "booted" || device.state === "booting")
      running.push(device);
    else available.push(device);
  }
  return { running, available, unavailable };
}

/** Mounts a fresh dialog per opening/worktree; closing unmounts it and resets all local state. */
export function EmulatorAddDialog() {
  const worktree = useEmulatorStore((state) => state.addWorktree);
  if (worktree === null) return null;
  return <EmulatorAddDialogForWorktree key={worktree} worktree={worktree} />;
}

function EmulatorAddDialogForWorktree({ worktree }: { worktree: string }) {
  const deviceList = useEmulatorStore((state) => state.devices[worktree]);
  const sessions = useWorktreeEmulatorSessions(worktree);
  const pendingIds = usePendingDeviceIds(worktree);
  const [search, setSearch] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const aliveRef = useRef(true);
  const requestIdRef = useRef(0);

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      requestIdRef.current += 1;
    };
  }, []);

  // Each time the dialog opens for a worktree, ask the backend for the current devices.
  useEffect(() => {
    void useEmulatorStore.getState().loadDevices(worktree, true);
  }, [worktree]);

  const devices = useMemo(() => deviceList?.devices ?? [], [deviceList]);
  const loading = deviceList?.loading === true;
  const loadError = deviceList?.error ?? null;
  const inUse = useMemo(() => {
    const ids = new Set<string>();
    for (const session of sessions) {
      if (session.state === "disconnected" || session.state === "stopped") {
        continue;
      }
      ids.add(session.deviceId);
    }
    return ids;
  }, [sessions]);

  const filtered = useMemo(() => {
    const pattern = search.trim().toLowerCase();
    if (!pattern) return devices;
    return devices.filter((device) =>
      `${device.name} ${device.id} ${device.osVersion ?? ""} ${device.apiLevel ?? ""} ${deviceStateLabel(device)} ${deviceMeta(device)}`
        .toLowerCase()
        .includes(pattern),
    );
  }, [devices, search]);
  const groups = useMemo(() => groupsOf(filtered), [filtered]);
  const selectedDevice =
    devices.find((device) => device.id === selectedId) ?? null;
  const canSubmit =
    selectedDevice !== null &&
    selectedDevice.isAvailable &&
    !inUse.has(selectedDevice.id) &&
    !pendingIds.has(selectedDevice.id) &&
    !starting;

  const choose = async (device: EmulatorDevice) => {
    if (starting) return;
    if (!device.isAvailable || inUse.has(device.id)) return;
    if (pendingForWorktree(worktree).has(device.id)) return;
    setSelectedId(device.id);
    setStarting(true);
    setError(null);
    setDevicePending(worktree, device.id, true);
    const requestId = requestIdRef.current + 1;
    requestIdRef.current = requestId;
    try {
      await addEmulatorForWorktree(worktree, device.id);
      setDevicePending(worktree, device.id, false);
      if (!aliveRef.current || requestId !== requestIdRef.current) return;
      setStarting(false);
      useEmulatorStore.getState().closeAdd();
    } catch (startError) {
      setDevicePending(worktree, device.id, false);
      if (!aliveRef.current || requestId !== requestIdRef.current) return;
      setError(errorMessage(startError));
      setStarting(false);
    }
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const target =
      selectedDevice ??
      (filtered.length > 0
        ? filtered.find(
            (device) =>
              device.isAvailable &&
              !inUse.has(device.id) &&
              !pendingIds.has(device.id),
          )
        : undefined);
    if (target) void choose(target);
  };

  const close = () => {
    useEmulatorStore.getState().closeAdd();
  };

  const refresh = () => {
    void useEmulatorStore.getState().loadDevices(worktree, true);
  };

  const renderGroup = (title: string, list: readonly EmulatorDevice[]) => {
    if (list.length === 0) return null;
    return (
      <div className="grid gap-1" key={title}>
        <p className="px-1 text-meta font-medium tracking-wide text-muted-foreground uppercase">
          {title}
        </p>
        <div className="grid gap-0.5">
          {list.map((device) => {
            const pending = pendingIds.has(device.id);
            const used = inUse.has(device.id);
            const disabled = !device.isAvailable || used || pending;
            const active = selectedId === device.id;
            return (
              <button
                key={device.id}
                type="button"
                aria-pressed={active}
                aria-disabled={disabled || undefined}
                data-emulator-device-option={device.id}
                data-emulator-device-pending={pending || undefined}
                disabled={disabled}
                onDoubleClick={() => {
                  if (!disabled) void choose(device);
                }}
                onClick={() => {
                  if (disabled) return;
                  setSelectedId(device.id);
                  setError(null);
                }}
                className={cn(
                  "flex w-full items-start gap-2 rounded-md border border-transparent px-2 py-1.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring/60",
                  disabled
                    ? "cursor-not-allowed opacity-55"
                    : "cursor-pointer hover:bg-sidebar-accent",
                  active && "border-ring/50 bg-accent text-accent-foreground",
                )}
              >
                <AndroidLogoIcon
                  aria-hidden="true"
                  className="mt-0.5 size-4 shrink-0 text-muted-foreground"
                />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-ui font-medium">
                    {device.name}
                  </span>
                  <span className="block truncate text-meta text-muted-foreground">
                    {deviceMeta(device)} · {deviceStateLabel(device)}
                    {device.id !== device.name ? ` · ${device.id}` : ""}
                  </span>
                  {pending ? (
                    <span
                      role="status"
                      className="flex items-center gap-1 text-meta text-agent"
                    >
                      <CircleNotchIcon
                        aria-hidden="true"
                        className="size-3 animate-spin motion-reduce:animate-none"
                      />
                      {text.starting}
                    </span>
                  ) : used ? (
                    <span className="block text-meta text-agent">
                      {text.inUse}
                    </span>
                  ) : null}
                  {!device.isAvailable && (
                    <span className="block wrap-anywhere text-meta text-muted-foreground">
                      {device.availabilityError ?? text.unavailable}
                    </span>
                  )}
                </span>
              </button>
            );
          })}
        </div>
      </div>
    );
  };

  const hideAction = starting || pendingIds.size > 0;

  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next) close();
      }}
    >
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{text.title}</DialogTitle>
          <DialogDescription>{text.description}</DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="grid gap-3">
          <div className="flex items-center gap-2">
            <Input
              autoFocus
              aria-label={text.searchPlaceholder}
              placeholder={text.searchPlaceholder}
              value={search}
              onChange={(event) => setSearch(event.target.value)}
              disabled={starting}
            />
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={starting || loading}
              onClick={refresh}
            >
              {text.refresh}
            </Button>
          </div>
          {error !== null && (
            <p
              role="alert"
              className="wrap-anywhere rounded-md border border-destructive/40 bg-destructive/10 px-2.5 py-1.5 text-meta text-destructive"
            >
              {error}
            </p>
          )}
          {loadError !== null ? (
            <div
              role="alert"
              className="grid gap-2 rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-meta text-destructive"
            >
              <p className="font-medium">{text.errorTitle}</p>
              <p className="wrap-anywhere">{loadError}</p>
              <div>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={refresh}
                >
                  {text.retry}
                </Button>
              </div>
            </div>
          ) : loading && devices.length === 0 ? (
            <p
              role="status"
              className="flex items-center gap-2 px-1 py-6 text-meta text-muted-foreground"
            >
              <CircleNotchIcon
                aria-hidden="true"
                className="size-4 animate-spin motion-reduce:animate-none"
              />
              {text.loading}
            </p>
          ) : devices.length === 0 ? (
            <div className="grid gap-1 rounded-md border border-dashed border-hairline px-3 py-5 text-center">
              <p className="text-ui">{text.empty}</p>
              <p className="text-meta text-muted-foreground">
                {text.emptyHint}
              </p>
            </div>
          ) : filtered.length === 0 ? (
            <p
              role="status"
              className="px-1 py-6 text-center text-meta text-muted-foreground"
            >
              {text.noMatches}
            </p>
          ) : (
            <ScrollArea className="max-h-[min(22rem,48dvh)] pr-1">
              <div className="grid gap-3">
                {renderGroup(text.groups.running, groups.running)}
                {renderGroup(text.groups.available, groups.available)}
                {renderGroup(text.groups.unavailable, groups.unavailable)}
              </div>
            </ScrollArea>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" onClick={close}>
              {hideAction ? text.hide : text.cancel}
            </Button>
            <Button type="submit" disabled={!canSubmit}>
              {starting ? (
                <>
                  <CircleNotchIcon
                    aria-hidden="true"
                    className="size-4 animate-spin motion-reduce:animate-none"
                  />
                  {text.starting}
                </>
              ) : (
                text.submit
              )}
            </Button>
          </DialogFooter>
        </form>
        {starting && (
          <p role="status" className="sr-only">
            {nodeText.state.starting}
          </p>
        )}
      </DialogContent>
    </Dialog>
  );
}
