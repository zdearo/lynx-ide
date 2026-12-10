import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { PerformanceStatus } from "@/bindings";
import { useConfigStore } from "@/config/config-store";
import {
  liveConnectionCommand,
  usePerformanceCaptureStore,
  watchPerformanceCaptureSettings,
} from "@/settings/performance-capture-store";
import { configSnapshot, TEST_CONFIG } from "@/test-support";

const mocks = vi.hoisted(() => ({
  status: vi.fn(),
  setActive: vi.fn(),
  exportReport: vi.fn(),
  discard: vi.fn(),
  liveConnection: vi.fn(),
  copyNative: vi.fn(),
  clipboard: vi.fn(),
  flush: vi.fn(),
  sync: vi.fn(),
}));

vi.mock("@/bindings", () => ({
  commands: {
    performanceStatus: mocks.status,
    performanceSetActive: mocks.setActive,
    performanceExport: mocks.exportReport,
    performanceDiscard: mocks.discard,
    performanceLiveConnection: mocks.liveConnection,
    performanceCopyLiveConnection: mocks.copyNative,
  },
}));

vi.mock("@/settings/performance-probe", () => ({
  flushPerformanceProbe: mocks.flush,
  syncPerformanceProbe: mocks.sync,
}));

const state = usePerformanceCaptureStore.getState;
const stopped = (hasData = true): PerformanceStatus => ({
  active: false,
  generation: 1,
  hasData,
});
const recording = { ...stopped(false), active: true };
const okay = <T>(data: T) => ({ status: "ok", data });
const connection = {
  url: "http://127.0.0.1:49163/v1/live",
  token: "test-performance-connection-token",
};
class TestClipboardItem {
  constructor(readonly data: Record<string, Promise<Blob>>) {}
}

beforeEach(() => {
  vi.resetAllMocks();
  usePerformanceCaptureStore.setState({
    enabled: true,
    status: undefined,
    operation: undefined,
    feedback: undefined,
  });
  mocks.status.mockResolvedValue(stopped(false));
  mocks.setActive.mockImplementation(async (active: boolean) =>
    okay(active ? recording : stopped()),
  );
  mocks.discard.mockResolvedValue(okay(stopped(false)));
  mocks.exportReport.mockResolvedValue(okay(true));
  mocks.liveConnection.mockResolvedValue(connection);
  mocks.copyNative.mockResolvedValue(okay(true));
  mocks.clipboard.mockResolvedValue(undefined);
  vi.stubGlobal("ClipboardItem", undefined);
  vi.stubGlobal("navigator", {
    clipboard: { writeText: mocks.clipboard },
    userAgent: "Desktop",
  });
});

afterEach(() => vi.unstubAllGlobals());

describe("performance capture shared by settings and the footer", () => {
  it("only reads capture status when the persisted setting is on", async () => {
    usePerformanceCaptureStore.setState({ enabled: false });
    const config = useConfigStore.getState();
    config.apply(configSnapshot());
    const unwatch = watchPerformanceCaptureSettings();
    try {
      await state().initialize();
      await state().start();
      expect(mocks.status).not.toHaveBeenCalled();
      expect(mocks.setActive).not.toHaveBeenCalled();

      config.apply(
        configSnapshot({ ...TEST_CONFIG, performance: { enabled: true } }),
      );
      await vi.waitFor(() => expect(state().status).toEqual(stopped(false)));
      expect(mocks.status).toHaveBeenCalledTimes(1);
      expect(mocks.setActive).not.toHaveBeenCalled();

      await state().start();
      config.apply(configSnapshot());
      expect(mocks.sync).toHaveBeenLastCalledWith(stopped(false));
      expect(state().status).toBeUndefined();
    } finally {
      unwatch();
    }
  });

  it("ignores stale active status when an opt-out arrives during an IPC request", async () => {
    let reply!: (value: PerformanceStatus) => void;
    mocks.status.mockReturnValueOnce(
      new Promise<PerformanceStatus>((resolve) => {
        reply = resolve;
      }),
    );
    const initializing = state().initialize();
    state().applyEnabled(false);
    reply(recording);
    await initializing;
    expect(state().status).toBeUndefined();
    expect(mocks.sync).not.toHaveBeenCalledWith(recording);
  });

  it("copies credentials only on request and while the current capture is active", async () => {
    await state().initialize();
    await state().copyConnection();
    expect(mocks.liveConnection).not.toHaveBeenCalled();
    await state().start();
    expect(mocks.clipboard).not.toHaveBeenCalled();
    await state().copyConnection();
    expect(mocks.clipboard).toHaveBeenCalledExactlyOnceWith(
      liveConnectionCommand(connection.url, connection.token, false),
    );
    expect(JSON.stringify(state())).not.toContain(connection.token);
  });

  it("does not copy a connection that reached the app after opt-out", async () => {
    let reply!: (value: typeof connection) => void;
    mocks.liveConnection.mockReturnValueOnce(
      new Promise<typeof connection>((resolve) => {
        reply = resolve;
      }),
    );
    await state().initialize();
    await state().start();
    const copying = state().copyConnection();
    state().applyEnabled(false);
    reply(connection);
    await copying;
    expect(mocks.clipboard).not.toHaveBeenCalled();
    expect(state().feedback).toBeUndefined();
  });

  it("starts a clipboard write on the click, before IPC supplies the command", async () => {
    let activeGesture = true;
    const write = vi.fn(async ([item]: TestClipboardItem[]) => {
      if (!activeGesture) throw new Error("Clipboard needs a user gesture");
      expect(await (await item.data["text/plain"]).text()).toBe(
        liveConnectionCommand(connection.url, connection.token, false),
      );
    });
    vi.stubGlobal("ClipboardItem", TestClipboardItem);
    vi.stubGlobal("navigator", { clipboard: { write }, userAgent: "Desktop" });
    let reply!: (value: typeof connection) => void;
    mocks.liveConnection.mockReturnValueOnce(
      new Promise<typeof connection>((resolve) => {
        reply = resolve;
      }),
    );
    await state().initialize();
    await state().start();

    const copying = state().copyConnection();
    activeGesture = false;
    expect(write).toHaveBeenCalledTimes(1);
    reply(connection);
    expect((await copying)?.message).toBe("Live connection command copied");
    expect(JSON.stringify(state())).not.toContain(connection.token);
  });

  it("does not resolve pending clipboard bytes when the recording changes", async () => {
    let copied: string | undefined;
    const write = vi.fn(async ([item]: TestClipboardItem[]) => {
      copied = await (await item.data["text/plain"]).text();
    });
    vi.stubGlobal("ClipboardItem", TestClipboardItem);
    vi.stubGlobal("navigator", { clipboard: { write }, userAgent: "Desktop" });
    let reply!: (value: typeof connection) => void;
    mocks.liveConnection.mockReturnValueOnce(
      new Promise<typeof connection>((resolve) => {
        reply = resolve;
      }),
    );
    await state().initialize();
    await state().start();

    const copying = state().copyConnection();
    usePerformanceCaptureStore.setState({
      status: { ...recording, generation: 2 },
    });
    reply(connection);
    expect(await copying).toBeUndefined();
    expect(copied).toBeUndefined();
  });

  it("copies through the Linux desktop without requesting WebKit clipboard access or exposing the token", async () => {
    vi.stubGlobal("navigator", { userAgent: "Linux" });
    await state().initialize();
    await state().start();
    expect((await state().copyConnection())?.message).toBe(
      "Live connection command copied",
    );
    expect(mocks.copyNative).toHaveBeenCalledExactlyOnceWith(
      recording.generation,
    );
    expect(mocks.liveConnection).not.toHaveBeenCalled();
    expect(mocks.clipboard).not.toHaveBeenCalled();
    expect(state().status).toEqual(recording);
  });

  it("initializes one native recorder even with both surfaces mounted", async () => {
    await Promise.all([state().initialize(), state().initialize()]);
    expect(mocks.status).toHaveBeenCalledTimes(1);
    expect(mocks.sync).toHaveBeenCalledWith(stopped(false));
    expect(state().status).toEqual(stopped(false));
  });

  it("keeps canceled captures available and prevents an accidental restart", async () => {
    await state().initialize();
    await state().start();
    mocks.exportReport.mockResolvedValueOnce(okay(false));
    await state().stopAndExport();

    expect(mocks.flush.mock.invocationCallOrder[0]).toBeLessThan(
      mocks.setActive.mock.invocationCallOrder[1],
    );
    expect(mocks.exportReport).toHaveBeenCalledTimes(1);
    expect(state().status).toEqual(stopped());
    await state().start();
    expect(mocks.setActive.mock.calls).toEqual([[true], [false]]);
  });

  it("clears a stopped capture after saving and permits recording again", async () => {
    await state().initialize();
    await state().start();
    await state().stopAndExport();
    expect(state().status).toEqual(stopped(false));

    await state().start();
    expect(mocks.setActive.mock.calls).toEqual([[true], [false], [true]]);
  });

  it("uses the stopped generation for explicit discard", async () => {
    mocks.status.mockResolvedValueOnce(stopped());
    await state().initialize();
    await state().discard();
    expect(mocks.discard).toHaveBeenCalledExactlyOnceWith(1);
    expect(state().status).toEqual(stopped(false));
  });

  it("keeps data for a retry after a save error", async () => {
    mocks.status.mockResolvedValueOnce(stopped());
    mocks.exportReport.mockResolvedValueOnce({
      status: "error",
      error: "Disk full",
    });
    await state().initialize();
    const failure = await state().exportReport();
    expect(failure?.detail).toBe("Disk full");
    expect(state().status).toEqual(stopped());
    await state().exportReport();
    expect(state().status).toEqual(stopped(false));
  });

  it("does not stop an active capture when exporting a snapshot in settings", async () => {
    await state().initialize();
    await state().start();
    await state().exportReport();
    expect(mocks.flush).toHaveBeenCalledTimes(1);
    expect(mocks.setActive.mock.calls).toEqual([[true]]);
    expect(state().status).toEqual(recording);
  });
});

describe("local live connection command", () => {
  it("uses the literal loopback destination, avoids proxies and streams without buffering", () => {
    const command = liveConnectionCommand(
      connection.url,
      connection.token,
      true,
    );
    expect(command).toContain(
      "curl.exe --disable --config - --noproxy 127.0.0.1 --no-buffer",
    );
    expect(command).toContain(`"Authorization: Bearer ${connection.token}"`);
    expect(command.endsWith(`"${connection.url}"`)).toBe(true);
    const posix = liveConnectionCommand(
      connection.url,
      connection.token,
      false,
    );
    expect(posix).toContain("printf '%s\\n' ");
    expect(posix.split(" | curl ")[1]).not.toContain(connection.token);
  });

  it.each([
    ["http://localhost:49163/v1/live", connection.token],
    ["http://127.0.0.1:49163/v1/live?x=y", connection.token],
    ["http://127.0.0.1:65536/v1/live", connection.token],
    [`${connection.url}\n`, connection.token],
    [connection.url, 'token-with-a-quote"; invalid'],
    [connection.url, `${connection.token}\n`],
    [connection.url, "short"],
  ])(
    "rejects an unexpected URL or unsupported credential shape",
    (url, token) => {
      expect(() => liveConnectionCommand(url, token, false)).toThrow();
    },
  );
});
