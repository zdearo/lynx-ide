import { describe, expect, it } from "vitest";

import { browserSignInUrl, findConnections } from "./bot-catalog-model";

describe("Bot connection catalog", () => {
  it("limits the choices to the three contracted apps and signed custom delivery", () => {
    expect(findConnections("")).toEqual([
      "github",
      "linear",
      "sentry",
      "webhook",
    ]);
    expect(findConnections("Slack Discord")).toEqual([]);
  });

  it("searches descriptions and provider-specific aliases", () => {
    expect(findConnections(" workflow  runs ")).toEqual(["github"]);
    expect(findConnections("LINEAR")).toEqual(["linear"]);
    expect(findConnections("exception")).toEqual(["sentry"]);
    expect(findConnections("signed incoming")).toEqual(["webhook"]);
  });

  it("only accepts provider-owned HTTPS for opening the browser", () => {
    expect(browserSignInUrl("github", "https://github.com/login/device")).toBe(
      "https://github.com/login/device",
    );
    expect(browserSignInUrl("linear", "https://mcp.linear.app/authorize")).toBe(
      "https://mcp.linear.app/authorize",
    );
    expect(
      browserSignInUrl(
        "sentry",
        "https://mcp.sentry.dev/oauth/authorize",
      )?.startsWith("https:"),
    ).toBe(true);
    for (const addr of [
      "http://github.com/login/device",
      "https://github.com.attacker.test/login/device",
      "https://github.com@attacker.test/login/device",
      "https://someone:secret@github.com/login/device",
      "https://github.com:8080/login/device",
      "https://github.com/login/device#fragment",
      "https://github.com/contact",
      "https://mcp.linear.app/authorize",
    ])
      expect(browserSignInUrl("github", addr)).toBeNull();
  });
});
