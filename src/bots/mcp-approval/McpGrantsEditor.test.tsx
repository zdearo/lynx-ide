import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { GrantView } from "@/bindings";
import { McpGrantsEditor } from "@/bots/mcp-approval/McpGrantsEditor";
import { copy } from "@/ui-copy";

const text = copy.bots.mcpApproval.confidential;

const current: GrantView = {
  server: "crm",
  tools: ["get_contact"],
  fingerprint: "abc123def456",
  current: true,
};
const stale: GrantView = { ...current, server: "notes", current: false };

function render(grants: GrantView[], servers: string[]): string {
  return renderToStaticMarkup(
    createElement(McpGrantsEditor, {
      grants,
      servers,
      busy: false,
      onGrant: () => {},
      onRevoke: () => {},
    }),
  );
}

describe("McpGrantsEditor", () => {
  it("names the granted tools and the connection they were granted for", () => {
    const markup = render([current], ["crm"]);

    expect(markup).toContain("get_contact");
    expect(markup).toContain(copy.bots.mcpApproval.fingerprint("abc123def456"));
    expect(markup).toContain(text.revokeLabel("crm"));
    expect(markup).not.toContain(text.stale);
  });

  it("says a grant whose connection changed does nothing until it is granted again", () => {
    const markup = render([stale], ["notes"]);

    expect(markup).toContain(text.stale);
  });

  it("keeps the grant button waiting until at least one tool is named", () => {
    const markup = render([], ["crm"]);

    expect(markup).toContain(text.none);
    expect(markup).toContain(`disabled=""`);
    expect(markup).not.toContain(text.noServers);
  });

  it("asks for a server first when the bot has none", () => {
    const markup = render([], []);

    expect(markup).toContain(text.noServers);
    expect(markup).not.toContain(text.grant);
  });
});
