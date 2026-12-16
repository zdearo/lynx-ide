import {
  commands,
  events,
  type EmulatorDevice as BackendEmulatorDevice,
  type EmulatorSession as BackendEmulatorSession,
} from "@/bindings";
import { isMockBackend } from "@/dev/mock-mode";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";

export type EmulatorRotation = 0 | 90 | 180 | 270;

export type EmulatorDeviceState = "shutdown" | "booting" | "booted" | "unknown";

/** One Android device known to the backend, either an AVD or a running emulator. */
export interface EmulatorDevice {
  id: string;
  name: string;
  state: EmulatorDeviceState;
  detail?: string | null;
  osVersion?: string | null;
  apiLevel?: string | null;
  isAvailable: boolean;
  availabilityError?: string | null;
  lastUsedAt?: string | null;
}

export type EmulatorSessionState =
  | "starting"
  | "booting"
  | "connected"
  | "disconnected"
  | "suspended"
  | "stopping"
  | "error"
  | "stopped";

/** One Android emulator attached to a worktree. Its id identifies the node on the Team map. */
export interface EmulatorSession {
  id: string;
  worktreePath: string;
  deviceId: string;
  deviceName: string;
  state: EmulatorSessionState;
  /** The physical display size of the device, when the backend knows it. */
  width: number | null;
  height: number | null;
  rotation: EmulatorRotation;
  error: string | null;
  /** Whether this session started and can stop the device it uses. */
  managed: boolean;
  title?: string | null;
}

/** One manual Team canvas edge granting an agent member access to an emulator session. */
export interface EmulatorLink {
  sessionId: string;
  memberId: string;
}

export type EmulatorFrameFormat = "image" | "bgra";

export interface EmulatorFrame {
  width: number;
  height: number;
  format: EmulatorFrameFormat;
  /** The image MIME type for `format: "image"` frames. */
  mimeType?: string | null;
  bytes: ArrayBuffer;
  seq?: number;
}

export interface EmulatorFrameListener {
  onFrame: (frame: EmulatorFrame) => void;
  onError?: (message: string) => void;
}

export type EmulatorTouchPhase = "begin" | "move" | "end";

/** A touch point in normalized device coordinates (0 at the top-left, 1 at the bottom-right). */
export interface EmulatorTouchPoint {
  phase: EmulatorTouchPhase;
  x: number;
  y: number;
}

export type EmulatorButton =
  "home" | "back" | "recents" | "power" | "volumeUp" | "volumeDown";

export interface EmulatorKeyInput {
  key: string;
  code?: string;
  shift?: boolean;
  control?: boolean;
  alt?: boolean;
  meta?: boolean;
}

export interface EmulatorEventListener {
  sessionChanged?: (session: EmulatorSession) => void;
  sessionRemoved?: (sessionId: string) => void;
  devicesChanged?: (worktreePath: string) => void;
  linksChanged?: (worktreePath: string) => void;
}

/**
 * The boundary between the emulator UI and the Tauri backend. Tests and the development mock can replace
 * the adapter through `setEmulatorApi`; the UI only ever calls this interface.
 */
export interface EmulatorApi {
  listDevices(worktreePath: string): Promise<EmulatorDevice[]>;
  listSessions(worktreePath: string): Promise<EmulatorSession[]>;
  startSession(input: {
    worktreePath: string;
    deviceId: string;
  }): Promise<EmulatorSession>;
  reconnectSession(sessionId: string): Promise<EmulatorSession>;
  disconnectSession(sessionId: string): Promise<void>;
  resumeSession(sessionId: string): Promise<void>;
  /** Ends the session. An external device is disconnected without being shut down; only a device Lynx started stops. */
  stopSession(sessionId: string): Promise<void>;
  setSessionVisible(sessionId: string, visible: boolean): Promise<void>;
  rotateSession(sessionId: string, rotation: EmulatorRotation): Promise<void>;
  listLinks(worktreePath: string): Promise<EmulatorLink[]>;
  setLink(
    sessionId: string,
    memberId: string,
    connected: boolean,
  ): Promise<EmulatorLink[]>;
  subscribe(listener: EmulatorEventListener): () => void;
  /** Starts receiving display frames for a session. Resolves to a stop function. */
  startFrameStream(
    sessionId: string,
    listener: EmulatorFrameListener,
  ): Promise<() => void>;
  sendTouch(
    sessionId: string,
    points: readonly EmulatorTouchPoint[],
  ): Promise<void>;
  sendButton(sessionId: string, button: EmulatorButton): Promise<void>;
  sendKey(sessionId: string, input: EmulatorKeyInput): Promise<void>;
  typeText(sessionId: string, text: string): Promise<void>;
}

const FRAME_POLL_MS = 16;
const FRAME_HIDDEN_POLL_MS = 250;
const FRAME_RETRY_MS = 500;
const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

type BackendInput = Parameters<typeof commands.emulatorInput>[1];

interface TouchCall {
  points: EmulatorTouchPoint[];
  resolves: Array<() => void>;
  rejects: Array<(error: unknown) => void>;
}

interface TouchQueue {
  running: boolean;
  calls: TouchCall[];
}

function normalizeRotation(value: number): EmulatorRotation {
  return value === 90 || value === 180 || value === 270 ? value : 0;
}

function normalizeDevice(device: BackendEmulatorDevice): EmulatorDevice {
  return {
    id: device.id,
    name: device.name,
    state: device.state,
    detail: device.detail ?? null,
    osVersion: device.osVersion ?? null,
    apiLevel: device.apiLevel ?? null,
    isAvailable: device.isAvailable,
    availabilityError: device.availabilityError ?? null,
    lastUsedAt: device.lastUsedAt ?? null,
  };
}

function normalizeSession(session: BackendEmulatorSession): EmulatorSession {
  return {
    id: session.id,
    worktreePath: session.worktreePath,
    deviceId: session.deviceId,
    deviceName: session.deviceName,
    state: session.state,
    width: session.width ?? null,
    height: session.height ?? null,
    rotation: normalizeRotation(session.rotation),
    error: session.error ?? null,
    managed: session.managed === true,
    title: session.title ?? null,
  };
}

function normalizeLink(link: EmulatorLink): EmulatorLink {
  return {
    sessionId: String(link.sessionId),
    memberId: String(link.memberId),
  };
}

function bytesOf(value: unknown): Uint8Array | null {
  if (value instanceof ArrayBuffer) return new Uint8Array(value);
  if (ArrayBuffer.isView(value)) {
    return new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
  }
  if (Array.isArray(value)) {
    if (value.length === 0) return null;
    return Uint8Array.from(value as number[]);
  }
  return null;
}

function copyBytes(bytes: Uint8Array): ArrayBuffer {
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  return copy.buffer as ArrayBuffer;
}

function imageInfo(
  bytes: Uint8Array,
): { width: number; height: number; mimeType: string } | null {
  if (
    bytes.byteLength >= 24 &&
    PNG_SIGNATURE.every((value, index) => bytes[index] === value)
  ) {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const width = view.getUint32(16, false);
    const height = view.getUint32(20, false);
    if (width > 0 && height > 0) {
      return { width, height, mimeType: "image/png" };
    }
    return null;
  }
  if (bytes.byteLength >= 4 && bytes[0] === 0xff && bytes[1] === 0xd8) {
    let index = 2;
    while (index + 9 < bytes.byteLength) {
      if (bytes[index] !== 0xff) {
        index += 1;
        continue;
      }
      let marker = bytes[index + 1];
      while (marker === 0xff && index + 2 < bytes.byteLength) {
        index += 1;
        marker = bytes[index + 1];
      }
      if (
        marker === 0xd8 ||
        marker === 0xd9 ||
        marker === 0x01 ||
        (marker >= 0xd0 && marker <= 0xd7)
      ) {
        index += 2;
        continue;
      }
      if (index + 4 > bytes.byteLength) break;
      const length = (bytes[index + 2] << 8) | bytes[index + 3];
      if (length < 2) break;
      const isSof =
        marker >= 0xc0 &&
        marker <= 0xcf &&
        marker !== 0xc4 &&
        marker !== 0xc8 &&
        marker !== 0xcc;
      if (isSof) {
        if (index + 9 > bytes.byteLength) break;
        const height = (bytes[index + 5] << 8) | bytes[index + 6];
        const width = (bytes[index + 7] << 8) | bytes[index + 8];
        if (width > 0 && height > 0) {
          return { width, height, mimeType: "image/jpeg" };
        }
        return null;
      }
      index += 2 + length;
    }
  }
  return null;
}

function createTauriEmulatorApi(): EmulatorApi {
  const subscribers = new Set<EmulatorEventListener>();
  const knownSessions = new Map<string, EmulatorSession>();
  const lastPublished = new Map<string, string>();
  let eventUnlisteners: Array<() => void> = [];
  let eventRegistration: Promise<void> | null = null;

  const remember = (session: EmulatorSession) => {
    knownSessions.set(session.id, session);
  };

  const publishSession = (session: EmulatorSession) => {
    remember(session);
    const key = JSON.stringify(session);
    if (lastPublished.get(session.id) === key) return;
    lastPublished.set(session.id, key);
    for (const listener of [...subscribers]) {
      listener.sessionChanged?.(session);
    }
  };

  const publishRemoved = (sessionId: string) => {
    knownSessions.delete(sessionId);
    lastPublished.delete(sessionId);
    for (const listener of [...subscribers]) {
      listener.sessionRemoved?.(sessionId);
    }
  };

  const publishDevices = (worktreePath: string) => {
    for (const listener of [...subscribers]) {
      listener.devicesChanged?.(worktreePath);
    }
  };

  const publishLinks = (worktreePath: string) => {
    for (const listener of [...subscribers]) {
      listener.linksChanged?.(worktreePath);
    }
  };

  const ensureEvents = () => {
    if (eventRegistration !== null || eventUnlisteners.length > 0) return;
    try {
      eventRegistration = Promise.all([
        events.emulatorSessionChanged.listen(({ payload }) => {
          publishSession(normalizeSession(payload.session));
        }),
        events.emulatorSessionRemoved.listen(({ payload }) => {
          publishRemoved(payload.sessionId);
        }),
        events.emulatorDevicesChanged.listen(({ payload }) => {
          publishDevices(payload.worktreePath);
        }),
        events.emulatorLinksChanged.listen(({ payload }) => {
          publishLinks(payload.worktreePath);
        }),
      ])
        .then((unlisteners) => {
          if (subscribers.size === 0) {
            for (const unlisten of unlisteners) {
              try {
                unlisten();
              } catch {
                // The window may already be closing.
              }
            }
            return;
          }
          eventUnlisteners = unlisteners;
        })
        .catch(() => undefined)
        .finally(() => {
          eventRegistration = null;
        });
    } catch {
      eventRegistration = null;
    }
  };

  const stopEventsIfIdle = () => {
    if (subscribers.size > 0) return;
    const unlisteners = eventUnlisteners;
    eventUnlisteners = [];
    for (const unlisten of unlisteners) {
      try {
        unlisten();
      } catch {
        // The event listener is already gone.
      }
    }
  };

  const sendInput = async (
    sessionId: string,
    input: BackendInput,
  ): Promise<void> => {
    await unwrap(commands.emulatorInput(sessionId, input));
  };

  const touchQueues = new Map<string, TouchQueue>();

  const coalesceTouchPoints = (
    points: readonly EmulatorTouchPoint[],
  ): EmulatorTouchPoint[] => {
    const result: EmulatorTouchPoint[] = [];
    for (const point of points) {
      const last = result[result.length - 1];
      if (point.phase === "move" && last?.phase === "move") {
        result[result.length - 1] = { ...point };
      } else {
        result.push({ ...point });
      }
    }
    return result;
  };

  const sendTouchPoints = (
    sessionId: string,
    points: readonly EmulatorTouchPoint[],
  ) =>
    sendInput(sessionId, {
      kind: "touch",
      points: points.map((point) => ({
        phase: point.phase,
        x: point.x,
        y: point.y,
      })),
    });

  const pumpTouch = (sessionId: string, queue: TouchQueue) => {
    if (queue.running) return;
    const call = queue.calls.shift();
    if (!call) {
      touchQueues.delete(sessionId);
      return;
    }
    queue.running = true;
    void sendTouchPoints(sessionId, call.points)
      .then(() => {
        for (const resolve of call.resolves) resolve();
      })
      .catch((error: unknown) => {
        for (const reject of call.rejects) reject(error);
      })
      .finally(() => {
        queue.running = false;
        pumpTouch(sessionId, queue);
      });
  };

  const enqueueTouch = (
    sessionId: string,
    points: readonly EmulatorTouchPoint[],
  ): Promise<void> =>
    new Promise<void>((resolve, reject) => {
      const normalized = coalesceTouchPoints(points);
      if (normalized.length === 0) {
        resolve();
        return;
      }
      let queue = touchQueues.get(sessionId);
      if (!queue) {
        queue = { running: false, calls: [] };
        touchQueues.set(sessionId, queue);
      }
      const last = queue.calls[queue.calls.length - 1];
      if (last && normalized.length === 1 && normalized[0].phase === "move") {
        const lastPoint = last.points[last.points.length - 1];
        if (lastPoint?.phase === "move") {
          last.points[last.points.length - 1] = normalized[0];
          last.resolves.push(resolve);
          last.rejects.push(reject);
          return;
        }
        if (lastPoint?.phase === "begin") {
          last.points.push(normalized[0]);
          last.resolves.push(resolve);
          last.rejects.push(reject);
          return;
        }
      }
      queue.calls.push({
        points: normalized,
        resolves: [resolve],
        rejects: [reject],
      });
      pumpTouch(sessionId, queue);
    });

  const refreshSession = async (sessionId: string): Promise<void> => {
    const known = knownSessions.get(sessionId);
    if (!known) return;
    try {
      const rows = await unwrap(commands.emulatorSessions(known.worktreePath));
      const updated = rows
        .map(normalizeSession)
        .find((session) => session.id === sessionId);
      if (updated) publishSession(updated);
    } catch {
      // Keep the previous session when the refresh fails.
    }
  };

  return {
    async listDevices(worktreePath) {
      const rows = await unwrap(commands.emulatorList(worktreePath));
      return rows.map(normalizeDevice);
    },

    async listSessions(worktreePath) {
      const rows = await unwrap(commands.emulatorSessions(worktreePath));
      const sessions = rows.map(normalizeSession);
      for (const session of sessions) remember(session);
      return sessions;
    },

    async startSession({ worktreePath, deviceId }) {
      const session = normalizeSession(
        await unwrap(commands.emulatorOpen(worktreePath, deviceId, null, true)),
      );
      publishSession(session);
      return session;
    },

    async reconnectSession(sessionId) {
      try {
        const session = normalizeSession(
          await unwrap(commands.emulatorReconnect(sessionId)),
        );
        publishSession(session);
        return session;
      } catch (error) {
        await refreshSession(sessionId);
        throw error;
      }
    },

    async disconnectSession(sessionId) {
      const session = normalizeSession(
        await unwrap(commands.emulatorClose(sessionId)),
      );
      publishSession(session);
    },

    async resumeSession(sessionId) {
      const session = normalizeSession(
        await unwrap(commands.emulatorResume(sessionId)),
      );
      publishSession(session);
    },

    async stopSession(sessionId) {
      const known = knownSessions.get(sessionId);
      const result = await unwrap(commands.emulatorStop(sessionId));
      for (const removed of result.removedSessions) publishRemoved(removed);
      if (known) publishDevices(known.worktreePath);
    },

    async setSessionVisible(sessionId, visible) {
      const session = normalizeSession(
        await unwrap(commands.emulatorVisibility(sessionId, visible)),
      );
      publishSession(session);
    },

    async rotateSession(sessionId, rotation) {
      await sendInput(sessionId, {
        kind: "rotate",
        rotation,
      });
    },

    async listLinks(worktreePath) {
      const rows = await unwrap(commands.emulatorLinks(worktreePath));
      return rows.map((link) => normalizeLink(link));
    },

    async setLink(sessionId, memberId, connected) {
      const rows = await unwrap(
        commands.emulatorSetLink(sessionId, memberId, connected),
      );
      return rows.map((link) => normalizeLink(link));
    },

    subscribe(listener) {
      subscribers.add(listener);
      ensureEvents();
      let active = true;
      return () => {
        if (!active) return;
        active = false;
        subscribers.delete(listener);
        stopEventsIfIdle();
      };
    },

    async startFrameStream(sessionId, listener) {
      let stopped = false;
      let timer: ReturnType<typeof setTimeout> | null = null;
      let after = 0;
      let inFlight = false;
      let lastError: string | null = null;

      const schedule = (delay: number) => {
        if (stopped) return;
        if (timer !== null) clearTimeout(timer);
        timer = setTimeout(() => {
          timer = null;
          void poll();
        }, delay);
      };

      const poll = async () => {
        if (stopped || inFlight) return;
        if (
          typeof document !== "undefined" &&
          document.visibilityState === "hidden"
        ) {
          schedule(FRAME_HIDDEN_POLL_MS);
          return;
        }
        inFlight = true;
        const startedAt =
          typeof performance !== "undefined" ? performance.now() : Date.now();
        try {
          const response = await unwrap(
            commands.emulatorFrame(sessionId, after),
          );
          if (stopped) return;
          const bytes = bytesOf(response);
          if (bytes !== null && bytes.byteLength > 4) {
            const header = new DataView(
              bytes.buffer,
              bytes.byteOffset,
              bytes.byteLength,
            );
            const seq = header.getUint32(0, true);
            const payload = bytes.subarray(4);
            const info = imageInfo(payload);
            if (info !== null) {
              after = seq;
              lastError = null;
              listener.onFrame({
                width: info.width,
                height: info.height,
                format: "image",
                mimeType: info.mimeType,
                bytes: copyBytes(payload),
                seq,
              });
            }
          }
          const elapsed =
            (typeof performance !== "undefined"
              ? performance.now()
              : Date.now()) - startedAt;
          schedule(Math.max(1, FRAME_POLL_MS - elapsed));
        } catch (error) {
          if (stopped) return;
          const message = errorMessage(error);
          if (lastError !== message) {
            lastError = message;
            listener.onError?.(message);
          }
          schedule(FRAME_RETRY_MS);
        } finally {
          inFlight = false;
        }
      };

      void poll();
      return () => {
        stopped = true;
        if (timer !== null) {
          clearTimeout(timer);
          timer = null;
        }
      };
    },

    sendTouch(sessionId, points) {
      return enqueueTouch(sessionId, points);
    },

    sendButton(sessionId, button) {
      return sendInput(sessionId, {
        kind: "button",
        button,
      });
    },

    sendKey(sessionId, input) {
      return sendInput(sessionId, {
        kind: "key",
        key: input.key,
        code: input.code ?? null,
        shift: input.shift ?? null,
        control: input.control ?? null,
        alt: input.alt ?? null,
        meta: input.meta ?? null,
      });
    },

    typeText(sessionId, text) {
      return sendInput(sessionId, {
        kind: "text",
        text,
      });
    },
  };
}

/** A small in-memory backend for `?mock=full`, so the map and states can be used in the browser. */
function createMockEmulatorApi(): EmulatorApi {
  const devices: EmulatorDevice[] = [
    {
      id: "emulator-5554",
      name: "Pixel 8",
      state: "booted",
      detail: "emulator",
      osVersion: "15",
      apiLevel: "35",
      isAvailable: true,
    },
    {
      id: "Medium_Phone_API_35",
      name: "Medium Phone",
      state: "shutdown",
      detail: "avd",
      osVersion: "15",
      apiLevel: "35",
      isAvailable: true,
    },
    {
      id: "Pixel_Tablet_API_34",
      name: "Pixel Tablet",
      state: "shutdown",
      detail: "avd",
      osVersion: "14",
      apiLevel: "34",
      isAvailable: true,
    },
  ];
  const sessions = new Map<string, EmulatorSession>();
  const listeners = new Set<EmulatorEventListener>();
  const links: EmulatorLink[] = [];
  let counter = 0;
  const emit = (session: EmulatorSession) => {
    for (const listener of listeners) listener.sessionChanged?.({ ...session });
  };
  const notifyLinks = (worktreePath: string) => {
    for (const listener of [...listeners])
      listener.linksChanged?.(worktreePath);
  };
  const linksOf = (worktreePath: string): EmulatorLink[] =>
    links
      .filter((link) => {
        const session = sessions.get(link.sessionId);
        return (
          session?.worktreePath === worktreePath &&
          (session.state === "connected" || session.state === "suspended")
        );
      })
      .map((link) => ({ ...link }))
      .sort(
        (a, b) =>
          a.sessionId.localeCompare(b.sessionId) ||
          a.memberId.localeCompare(b.memberId),
      );
  const removeLinksForSession = (sessionId: string) => {
    for (let index = links.length - 1; index >= 0; index -= 1) {
      if (links[index]?.sessionId === sessionId) links.splice(index, 1);
    }
  };
  const requireSession = (sessionId: string): EmulatorSession => {
    const session = sessions.get(sessionId);
    if (!session) throw new Error("The emulator session is no longer open.");
    return session;
  };
  const update = (
    session: EmulatorSession,
    patch: Partial<EmulatorSession>,
  ) => {
    Object.assign(session, patch);
    emit(session);
    return { ...session };
  };
  return {
    async listDevices() {
      return devices.map((device) => ({ ...device }));
    },
    async listSessions(worktreePath) {
      return [...sessions.values()]
        .filter((session) => session.worktreePath === worktreePath)
        .map((session) => ({ ...session }));
    },
    async startSession({ worktreePath, deviceId }) {
      const device =
        devices.find((item) => item.id === deviceId) ??
        devices.find((item) => item.name === deviceId);
      if (!device || !device.isAvailable) {
        throw new Error("The selected Android emulator is not available.");
      }
      counter += 1;
      const session: EmulatorSession = {
        id: `mock-emulator-${counter}`,
        worktreePath,
        deviceId: device.id,
        deviceName: device.name,
        state: "starting",
        width: 1080,
        height: 2400,
        rotation: 0,
        error: null,
        managed: device.state !== "booted",
      };
      sessions.set(session.id, session);
      emit(session);
      await new Promise((resolve) => setTimeout(resolve, 650));
      return update(session, { state: "connected" });
    },
    async reconnectSession(sessionId) {
      const session = requireSession(sessionId);
      update(session, { state: "starting", error: null });
      await new Promise((resolve) => setTimeout(resolve, 250));
      const reconnected = update(session, { state: "connected" });
      notifyLinks(session.worktreePath);
      return reconnected;
    },
    async disconnectSession(sessionId) {
      const session = requireSession(sessionId);
      update(session, { state: "disconnected" });
      removeLinksForSession(sessionId);
      notifyLinks(session.worktreePath);
    },
    async resumeSession(sessionId) {
      const session = requireSession(sessionId);
      update(session, { state: "connected", error: null });
      notifyLinks(session.worktreePath);
    },
    async stopSession(sessionId) {
      const session = requireSession(sessionId);
      update(session, { state: "stopping" });
      await new Promise((resolve) => setTimeout(resolve, 200));
      if (session.managed) {
        const device = devices.find((item) => item.id === session.deviceId);
        if (device) device.state = "shutdown";
      }
      removeLinksForSession(sessionId);
      sessions.delete(sessionId);
      for (const listener of listeners) listener.sessionRemoved?.(sessionId);
      notifyLinks(session.worktreePath);
    },
    async setSessionVisible(sessionId, visible) {
      const session = sessions.get(sessionId);
      if (!session) return;
      if (!visible && session.state === "connected") {
        update(session, { state: "suspended" });
      } else if (visible && session.state === "suspended") {
        update(session, { state: "connected" });
      }
    },
    async rotateSession(sessionId, rotation) {
      const session = requireSession(sessionId);
      update(session, { rotation });
    },
    async listLinks(worktreePath) {
      return linksOf(worktreePath);
    },
    async setLink(sessionId, memberId, connected) {
      const session = requireSession(sessionId);
      if (connected) {
        if (session.state !== "connected" && session.state !== "suspended") {
          throw new Error("The emulator session is not connected.");
        }
        if (
          !links.some(
            (link) =>
              link.sessionId === sessionId && link.memberId === memberId,
          )
        ) {
          links.push({ sessionId, memberId });
        }
      } else {
        const index = links.findIndex(
          (link) => link.sessionId === sessionId && link.memberId === memberId,
        );
        if (index !== -1) links.splice(index, 1);
      }
      notifyLinks(session.worktreePath);
      return linksOf(session.worktreePath);
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    async startFrameStream(sessionId, listener) {
      const session = sessions.get(sessionId);
      if (!session) throw new Error("The emulator session is no longer open.");
      if (typeof document === "undefined") return () => undefined;
      let stopped = false;
      let timer: number | null = null;
      const paint = () => {
        if (stopped) return;
        const landscape = session.rotation === 90 || session.rotation === 270;
        const width = landscape ? 600 : 270;
        const height = landscape ? 270 : 600;
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        const context = canvas.getContext("2d");
        if (!context) return;
        const gradient = context.createLinearGradient(0, 0, width, height);
        gradient.addColorStop(0, "#132033");
        gradient.addColorStop(1, "#1e3a2f");
        context.fillStyle = gradient;
        context.fillRect(0, 0, width, height);
        context.fillStyle = "#0b1220";
        context.fillRect(0, 0, width, 22);
        context.fillStyle = "#e6edf7";
        context.font = "12px sans-serif";
        context.fillText("9:41", 12, 15);
        const cell = Math.min(width, height) * 0.16;
        const gap = cell * 0.24;
        const startX = (width - (4 * cell + 3 * gap)) / 2;
        const startY = height * 0.2;
        for (let row = 0; row < 5; row += 1) {
          for (let column = 0; column < 4; column += 1) {
            context.fillStyle =
              (row + column) % 3 === 0
                ? "#3ddc84"
                : (row + column) % 3 === 1
                  ? "#60a5fa"
                  : "#f59e0b";
            context.globalAlpha = 0.85;
            context.beginPath();
            context.roundRect(
              startX + column * (cell + gap),
              startY + row * (cell + gap),
              cell,
              cell,
              cell * 0.22,
            );
            context.fill();
          }
        }
        context.globalAlpha = 1;
        context.fillStyle = "#0b1220";
        context.fillRect(0, height - 18, width, 18);
        context.fillStyle = "#e6edf7";
        context.fillRect(width / 2 - 34, height - 10, 68, 4);
        canvas.toBlob((blob) => {
          if (!blob || stopped) return;
          void blob.arrayBuffer().then((bytes) => {
            if (!stopped) {
              listener.onFrame({
                width,
                height,
                format: "image",
                mimeType: "image/png",
                bytes,
              });
            }
          });
        }, "image/png");
      };
      paint();
      timer = window.setInterval(paint, 1000);
      return () => {
        stopped = true;
        if (timer !== null) window.clearInterval(timer);
      };
    },
    async sendTouch() {},
    async sendButton() {},
    async sendKey() {},
    async typeText() {},
  };
}

let implementation: EmulatorApi | null = null;

/** Replaces the backend adapter, for tests or the final IPC integration. */
export function setEmulatorApi(api: EmulatorApi | null): void {
  implementation = api;
}

function backend(): EmulatorApi {
  if (implementation === null) {
    if (
      import.meta.env.DEV &&
      typeof window !== "undefined" &&
      isMockBackend()
    ) {
      implementation = createMockEmulatorApi();
    } else {
      implementation = createTauriEmulatorApi();
    }
  }
  return implementation;
}

/** The API used by the emulator UI. Every call is forwarded to the current adapter. */
export const emulatorApi: EmulatorApi = {
  listDevices: (worktreePath) => backend().listDevices(worktreePath),
  listSessions: (worktreePath) => backend().listSessions(worktreePath),
  startSession: (input) => backend().startSession(input),
  reconnectSession: (sessionId) => backend().reconnectSession(sessionId),
  disconnectSession: (sessionId) => backend().disconnectSession(sessionId),
  resumeSession: (sessionId) => backend().resumeSession(sessionId),
  stopSession: (sessionId) => backend().stopSession(sessionId),
  setSessionVisible: (sessionId, visible) =>
    backend().setSessionVisible(sessionId, visible),
  rotateSession: (sessionId, rotation) =>
    backend().rotateSession(sessionId, rotation),
  listLinks: (worktreePath) => backend().listLinks(worktreePath),
  setLink: (sessionId, memberId, connected) =>
    backend().setLink(sessionId, memberId, connected),
  subscribe: (listener) => backend().subscribe(listener),
  startFrameStream: (sessionId, listener) =>
    backend().startFrameStream(sessionId, listener),
  sendTouch: (sessionId, points) => backend().sendTouch(sessionId, points),
  sendButton: (sessionId, button) => backend().sendButton(sessionId, button),
  sendKey: (sessionId, input) => backend().sendKey(sessionId, input),
  typeText: (sessionId, text) => backend().typeText(sessionId, text),
};
