import { beforeEach, describe, expect, it, vi } from "vitest";

import type { AppConfig } from "@/bindings";
import { updateSettings } from "@/settings/update-settings";

const mock = vi.hoisted(() => ({
  config: {} as AppConfig,
  save: vi.fn<(next: AppConfig) => Promise<void>>(),
}));

vi.mock("@/config/config-store", () => ({
  currentConfig: () => mock.config,
  useConfigStore: { getState: () => ({ save: mock.save }) },
}));

beforeEach(() => {
  mock.config = {
    terminal: { fontSize: 13 },
    worktrees: { directory: null },
  } as AppConfig;
  mock.save.mockReset().mockImplementation(async (next) => {
    mock.config = next;
  });
});

describe("settings edits", () => {
  it("builds each queued update on the latest saved snapshot", async () => {
    const first = updateSettings((config) => ({
      ...config,
      terminal: { ...config.terminal, fontSize: 14 },
    }));
    const second = updateSettings((config) => ({
      ...config,
      worktrees: { directory: "/worktrees" },
    }));

    await Promise.all([first, second]);
    expect(mock.save).toHaveBeenCalledTimes(2);
    expect(mock.config.terminal.fontSize).toBe(14);
    expect(mock.config.worktrees.directory).toBe("/worktrees");
  });

  it("keeps the queue open after a failed write and skips unchanged config", async () => {
    mock.save.mockRejectedValueOnce(new Error("could not write configuration"));
    const refused = updateSettings((config) => ({ ...config }));
    const unchanged = updateSettings((config) => config);
    const next = updateSettings((config) => ({
      ...config,
      worktrees: { directory: "/worktrees" },
    }));

    await expect(refused).rejects.toThrow("could not write configuration");
    await unchanged;
    await next;
    expect(mock.save).toHaveBeenCalledTimes(2);
    expect(mock.config.worktrees.directory).toBe("/worktrees");
  });
});
