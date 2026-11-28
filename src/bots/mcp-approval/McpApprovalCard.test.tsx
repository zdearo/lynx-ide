import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { McpApprovalCard } from "@/bots/mcp-approval/McpApprovalCard";
import type { McpApprovalView } from "@/bots/mcp-approval/mcp-approval-model";
import { copy } from "@/ui-copy";

const approval: McpApprovalView = {
  id: "req-1",
  server: "crm",
  tool: "send_email",
  target: "crm-server",
  fingerprint: "abc123def456",
  argumentsText: '{\n  "body": "<b>oi</b>",\n  "to": "ana@example.com"\n}',
};

function render(busy: boolean): string {
  return renderToStaticMarkup(
    createElement(McpApprovalCard, { approval, busy, onAnswer: () => {} }),
  );
}

describe("McpApprovalCard", () => {
  it("shows the exact arguments as text, so the person sees what approving runs", () => {
    const markup = render(false);

    expect(markup).toContain("ana@example.com");
    // Markup inside an argument is shown as text, never rendered.
    expect(markup).toContain("&lt;b&gt;oi&lt;/b&gt;");
  });

  it("names the tool, the connection and where it goes, with the connection's short fingerprint", () => {
    const markup = render(false);

    expect(markup).toContain("send_email");
    expect(markup).toContain("crm-server");
    expect(markup).toContain(copy.bots.mcpApproval.fingerprint("abc123def456"));
  });

  it("offers exactly the two answers, enabled when nothing is being sent", () => {
    const markup = render(false);

    expect(markup).toContain(copy.bots.mcpApproval.approve);
    expect(markup).toContain(copy.bots.mcpApproval.reject);
    expect(markup).not.toContain('disabled=""');
  });

  it("disables both answers while one is being sent, so a double click cannot answer twice", () => {
    const markup = render(true);

    expect(markup.match(/disabled=""/g)).toHaveLength(2);
  });
});
