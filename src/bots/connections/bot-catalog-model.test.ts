import { describe, expect, it } from "vitest";

import {
  browserSignInUrl,
  findConnections,
  findReceivers,
} from "./bot-catalog-model";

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

  it("separates trigger sources from CI notifications and custom senders", () => {
    expect(findReceivers("github webhook")).toEqual(["githubEvents", "github"]);
    expect(findReceivers("pr triggers")).toEqual(["githubEvents"]);
    expect(findReceivers("ci alerts")).toEqual(["github"]);
    expect(findReceivers("custom signed")).toEqual(["generic"]);
    expect(findReceivers("sentry")).toEqual([]);
  });

  it("only accepts provider-owned HTTPS for opening the browser", () => {
    expect(
      browserSignInUrl(
        "github",
        "https://github.com/login/oauth/authorize?state=fixture",
      ),
    ).toBe("https://github.com/login/oauth/authorize?state=fixture");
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
      "https://github.com/login/device",
      "http://github.com/login/oauth/authorize",
      "https://github.com.attacker.test/login/oauth/authorize",
      "https://github.com@attacker.test/login/oauth/authorize",
      "https://someone:secret@github.com/login/oauth/authorize",
      "https://github.com:8080/login/oauth/authorize",
      "https://github.com/login/oauth/authorize#fragment",
      "https://github.com/contact",
      "https://mcp.linear.app/authorize",
    ])
      expect(browserSignInUrl("github", addr)).toBeNull();
  });
});
