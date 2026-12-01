import { beforeEach, describe, expect, it, vi } from "vitest";

import { commands } from "@/bindings";
import {
  currentConfig,
  friendlyConfigError,
  useConfigStore,
} from "@/config/config-store";
import { TEST_CONFIG, configSnapshot, failure, ok } from "@/test-support";

vi.mock("@/bindings", () => ({
  commands: { getConfig: vi.fn(), updateConfig: vi.fn() },
}));

const api = vi.mocked(commands);
const initialState = useConfigStore.getState();

function snapshot(fontSize: number) {
  return configSnapshot({
    ...TEST_CONFIG,
    terminal: { ...TEST_CONFIG.terminal, fontSize },
  });
}

beforeEach(() => {
  vi.resetAllMocks();
  useConfigStore.setState(initialState, true);
});

describe("config store", () => {
  it("loads the snapshot", async () => {
    api.getConfig.mockResolvedValue(ok(snapshot(13)));
    await useConfigStore.getState().load();
    expect(useConfigStore.getState().snapshot?.config.terminal.fontSize).toBe(
      13,
    );
  });

  it("keeps the saved snapshot the backend returns", async () => {
    const next = snapshot(16);
    api.updateConfig.mockResolvedValue(ok(next));

    await useConfigStore.getState().save(next.config);

    expect(api.updateConfig).toHaveBeenCalledWith(next.config);
    expect(useConfigStore.getState().snapshot).toEqual(next);
  });

  it("rejects with the reason and keeps the previous snapshot when the backend refuses", async () => {
    useConfigStore.setState({ snapshot: snapshot(13) });
    api.updateConfig.mockResolvedValue(
      failure("invalidConfig", "terminal.fontSize: must be between 8 and 32"),
    );

    await expect(
      useConfigStore.getState().save(snapshot(99).config),
    ).rejects.toMatchObject({ kind: "invalidConfig" });
    expect(useConfigStore.getState().snapshot?.config.terminal.fontSize).toBe(
      13,
    );
  });

  it("applies a snapshot pushed after an outside edit", () => {
    useConfigStore.getState().apply(snapshot(20));
    expect(useConfigStore.getState().snapshot?.config.terminal.fontSize).toBe(
      20,
    );
  });
});

describe("before the first snapshot", () => {
  it("has no config to read, so nothing renders from a guessed one", () => {
    expect(useConfigStore.getState().snapshot).toBeNull();
    expect(() => currentConfig()).toThrow(/before its first snapshot/);
  });

  it("takes the defaults from the snapshot the backend sends", async () => {
    api.getConfig.mockResolvedValue(ok(configSnapshot()));
    await useConfigStore.getState().load();
    expect(useConfigStore.getState().snapshot?.defaults).toEqual(TEST_CONFIG);
  });
});

describe("when the config cannot be read", () => {
  it("keeps the reason and no snapshot, and a retry that succeeds clears the reason", async () => {
    api.getConfig.mockResolvedValueOnce(
      failure("brokenConfigFile", "the config file cannot be read"),
    );

    await useConfigStore.getState().load();

    expect(useConfigStore.getState().snapshot).toBeNull();
    expect(useConfigStore.getState().loadError).toBe(
      "the config file cannot be read",
    );

    api.getConfig.mockResolvedValueOnce(ok(configSnapshot()));
    await useConfigStore.getState().load();

    expect(useConfigStore.getState().snapshot).not.toBeNull();
    expect(useConfigStore.getState().loadError).toBeNull();
  });
});

describe("friendlyConfigError", () => {
  it("drops the key prefix", () => {
    expect(
      friendlyConfigError("terminal.fontSize: must be between 8 and 32"),
    ).toBe("must be between 8 and 32");
  });

  it("leaves messages without a prefix alone", () => {
    expect(friendlyConfigError("something broke")).toBe("something broke");
  });
});
