import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { McpPolicyEditor } from "./McpPolicyEditor";
import type { McpServerRule } from "./mcp-approval-model";

const rules: McpServerRule[] = [
  { server: "docs", mode: "none", tools: [] },
  { server: "issues", mode: "tools", tools: ["create_issue"] },
  { server: "reports", mode: "all", tools: [] },
];

function render(items: McpServerRule[], single = false) {
  return renderToStaticMarkup(
    <McpPolicyEditor
      rules={items}
      saving={null}
      failed={null}
      single={single}
      onSave={vi.fn()}
    />,
  );
}

describe("MCP approval overview", () => {
  it("summarizes saved policies without showing a form for every server", () => {
    const view = render(rules);
    expect(view).toContain("Bot default");
    expect(view).toContain("Ask for 1 tool");
    expect(view).toContain("Every tool");
    expect(view).not.toContain("Save rule");
    expect(view).not.toContain("Confidential sources");
  });

  it("uses a named tool approval row inside the individual server", () => {
    const view = render(rules.slice(0, 1), true);
    expect(view).toContain("Tool approval");
    expect(view).not.toContain("Choose when each MCP server");
    expect(render([], true)).toContain("This server is no longer configured.");
  });
});
