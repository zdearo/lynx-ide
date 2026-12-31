import { expect, it } from "vitest";

import { diagnosticsText } from "./machine-diagnostics";

it("says what happened, where and when", () => {
  expect(
    diagnosticsText({
      version: "1.0.0",
      alias: "box",
      status: "offline",
      at: new Date(0),
    }),
  ).toBe(
    "Lynx 1.0.0\nHost: box\nState: offline\nDetail: none\nAt: 1970-01-01T00:00:00.000Z",
  );
});
