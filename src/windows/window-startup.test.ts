import { describe, expect, it, vi } from "vitest";

import { startWindow } from "@/windows/window-startup";

function deferred<T = void>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("startWindow", () => {
  it("confirms readiness only after bootstrap and all critical loads finish", async () => {
    const order: string[] = [];
    const workspace = deferred();
    const config = deferred();
    const terminal = deferred();
    const starting = startWindow({
      bootstrap: async () => {
        order.push("bootstrap");
      },
      loadWorkspace: () => {
        order.push("workspace:start");
        return workspace.promise;
      },
      loadConfig: () => {
        order.push("config:start");
        return config.promise;
      },
      loadTerminal: () => {
        order.push("terminal:start");
        return terminal.promise;
      },
      markReady: async () => {
        order.push("ready");
      },
    });
    await Promise.resolve();
    await Promise.resolve();
    expect(order).toEqual([
      "bootstrap",
      "workspace:start",
      "config:start",
      "terminal:start",
    ]);
    workspace.resolve();
    await Promise.resolve();
    expect(order).not.toContain("ready");
    config.resolve();
    terminal.resolve();
    await starting;
    expect(order.at(-1)).toBe("ready");
  });

  it("never confirms readiness when bootstrap fails", async () => {
    const markReady = vi.fn(async () => {});
    const loadWorkspace = vi.fn(async () => {});

    await expect(
      startWindow({
        bootstrap: async () => {
          throw new Error("snapshot failed");
        },
        loadWorkspace,
        loadConfig: async () => {},
        loadTerminal: async () => {},
        markReady,
      }),
    ).rejects.toThrow("snapshot failed");

    expect(loadWorkspace).not.toHaveBeenCalled();
    expect(markReady).not.toHaveBeenCalled();
  });

  it("does not confirm when a critical load fails, and allows a retry", async () => {
    const markReady = vi.fn(async () => {});
    let failWorkspace = true;
    const steps = {
      bootstrap: async () => {},
      loadWorkspace: async () => {
        if (failWorkspace) throw new Error("workspace failed");
      },
      loadConfig: async () => {},
      loadTerminal: async () => {},
      markReady,
    };

    await expect(startWindow(steps)).rejects.toThrow("workspace failed");
    expect(markReady).not.toHaveBeenCalled();

    failWorkspace = false;
    await startWindow(steps);
    expect(markReady).toHaveBeenCalledTimes(1);
  });

  it("lets a failed confirmation be retried", async () => {
    const markReady = vi
      .fn<() => Promise<void>>()
      .mockRejectedValueOnce(new Error("confirmation refused"))
      .mockResolvedValueOnce(undefined);
    const steps = {
      bootstrap: async () => {},
      loadWorkspace: async () => {},
      loadConfig: async () => {},
      loadTerminal: async () => {},
      markReady,
    };

    await expect(startWindow(steps)).rejects.toThrow("confirmation refused");
    await startWindow(steps);
    expect(markReady).toHaveBeenCalledTimes(2);
  });
});
