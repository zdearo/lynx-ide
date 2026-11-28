import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { McpApprovalCards } from "@/bots/mcp-approval/McpApprovalList";
import type { McpApprovalView } from "@/bots/mcp-approval/mcp-approval-model";
import { copy } from "@/ui-copy";

const approval: McpApprovalView = {
  id: "req-1",
  server: "crm",
  tool: "send_email",
  target: "crm-server",
  fingerprint: "abc123def456",
  argumentsText: '{\n  "to": "ana@example.com"\n}',
};

function render(
  waiting: McpApprovalView[],
  busy: string[],
  error: string | null,
): string {
  return renderToStaticMarkup(
    createElement(McpApprovalCards, {
      waiting,
      busy: new Set(busy),
      error,
      onAnswer: () => {},
    }),
  );
}

describe("McpApprovalCards", () => {
  it("renders nothing when no request waits and no answer failed", () => {
    expect(render([], [], null)).toBe("");
  });

  it("shows each waiting request as its own card, with the exact arguments", () => {
    const markup = render([approval], [], null);

    expect(markup).toContain("ana@example.com");
    expect(markup).toContain(copy.bots.mcpApproval.approve);
  });

  it("disables the answer of a request whose answer is being sent", () => {
    const markup = render([approval], ["req-1"], null);

    expect(markup).toContain(`disabled=""`);
  });

  it("says why the last answer failed, beside the requests", () => {
    const markup = render([approval], [], "no approval request with that id");

    expect(markup).toContain(
      `${copy.bots.mcpApproval.failed}: no approval request with that id`,
    );
    expect(markup).toContain('role="alert"');
  });
});
