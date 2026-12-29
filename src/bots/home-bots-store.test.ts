import { beforeEach, describe, expect, it } from "vitest";

import { useHomeBotsStore } from "./home-bots-store";

describe("home bots", () => {
  beforeEach(() => useHomeBotsStore.setState({ pinned: [], open: false }));

  it("pins at most three and unpins on a second pick", () => {
    const { toggle } = useHomeBotsStore.getState();
    for (const id of ["a", "b", "c", "d"]) toggle(id);
    expect(useHomeBotsStore.getState().pinned).toEqual(["a", "b", "c"]);
    toggle("b");
    expect(useHomeBotsStore.getState().pinned).toEqual(["a", "c"]);
  });
});
