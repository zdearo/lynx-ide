import { describe, expect, it } from "vitest";

import {
  MAX_RULE_TOOLS,
  canAnswer,
  parseToolNames,
  ruleHasChanges,
  ruleProblem,
  withoutAnswered,
  type McpApprovalView,
} from "@/bots/mcp-approval/mcp-approval-model";

const request = (id: string): McpApprovalView => ({
  id,
  server: "crm",
  tool: "send_email",
  target: "crm-server",
  fingerprint: "abc123def456",
  argumentsText: '{\n  "to": "ana@example.com"\n}',
});

describe("parseToolNames", () => {
  it("splits on commas and spaces, keeps the order typed, and drops repeats", () => {
    expect(
      parseToolNames("send_email, delete_thread  send_email\nget.contact"),
    ).toEqual(["send_email", "delete_thread", "get.contact"]);
  });

  it("is empty for nothing but separators", () => {
    expect(parseToolNames("  ,, \n ")).toEqual([]);
  });
});

describe("ruleProblem", () => {
  it("asks for nothing from a rule that protects every tool or none", () => {
    expect(ruleProblem("all", [])).toBeNull();
    expect(ruleProblem("none", ["junk name"])).toBeNull();
  });

  it("refuses a tool rule that names no tool", () => {
    expect(ruleProblem("tools", [])).toEqual({ kind: "noTools" });
  });

  it("refuses more tools than the app keeps in one rule", () => {
    const names = Array.from(
      { length: MAX_RULE_TOOLS + 1 },
      (_, index) => `tool_${index}`,
    );
    expect(ruleProblem("tools", names)).toEqual({ kind: "tooMany" });
    expect(ruleProblem("tools", names.slice(0, MAX_RULE_TOOLS))).toBeNull();
  });

  it("names the tool names the app would refuse, so the person can fix them", () => {
    expect(ruleProblem("tools", ["send_email", "bad name", "x/y", ""])).toEqual(
      {
        kind: "invalid",
        names: ["bad name", "x/y", ""],
      },
    );
  });

  it("accepts the names the app accepts", () => {
    expect(
      ruleProblem("tools", [
        "send_email",
        "delete-thread",
        "get.contact",
        "A1_b",
      ]),
    ).toBeNull();
  });
});

describe("ruleHasChanges", () => {
  it("does not resave an unchanged selection just because the names were reordered", () => {
    expect(
      ruleHasChanges(
        { server: "crm", mode: "tools", tools: ["read", "send"] },
        "tools",
        ["send", "read"],
      ),
    ).toBe(false);
  });

  it("detects a changed mode or a different set of tools", () => {
    const saved = { server: "crm", mode: "tools", tools: ["send"] } as const;
    const rule = { ...saved, tools: [...saved.tools] };
    expect(ruleHasChanges(rule, "all", [])).toBe(true);
    expect(ruleHasChanges(rule, "tools", ["read"])).toBe(true);
    expect(ruleHasChanges(rule, "tools", ["read", "send"])).toBe(true);
  });
});

describe("answering a request", () => {
  it("sends one answer at a time for the same request, but not for another one", () => {
    const inFlight = new Set(["req-1"]);

    expect(canAnswer(inFlight, "req-1")).toBe(false);
    expect(canAnswer(inFlight, "req-2")).toBe(true);
  });

  it("removes only the request that was answered, and nothing else", () => {
    const waiting = [request("req-1"), request("req-2")];

    expect(withoutAnswered(waiting, "req-1").map((item) => item.id)).toEqual([
      "req-2",
    ]);
    expect(waiting).toHaveLength(2);
    expect(withoutAnswered(waiting, "gone")).toHaveLength(2);
  });
});
