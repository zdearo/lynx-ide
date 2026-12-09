import { beforeEach, describe, expect, it, vi } from "vitest";

import type { PerformanceStatus } from "@/bindings";
import { usePerformanceCaptureStore } from "@/settings/performance-capture-store";

const mocks = vi.hoisted(() => ({
  status: vi.fn(),
  setActive: vi.fn(),
  exportReport: vi.fn(),
  discard: vi.fn(),
  flush: vi.fn(),
  sync: vi.fn(),
}));

vi.mock("@/bindings", () => ({
  commands: {
    performanceStatus: mocks.status,
    performanceSetActive: mocks.setActive,
    performanceExport: mocks.exportReport,
    performanceDiscard: mocks.discard,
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

beforeEach(() => {
  vi.resetAllMocks();
  usePerformanceCaptureStore.setState({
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
});

describe("performance capture shared by settings and the footer", () => {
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
