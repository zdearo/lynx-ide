import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { AccessRequest } from "@/bindings";
import { AccessRequestCard } from "@/bots/AccessRequestCard";
import { copy } from "@/ui-copy";

function render(request: Partial<AccessRequest>, busy = false): string {
  return renderToStaticMarkup(
    createElement(AccessRequestCard, {
      request: {
        kind: "configuration",
        items: [],
        repoId: null,
        state: "pending",
        ...request,
      } as AccessRequest,
      reason: "Motivo do bot",
      busy,
      onDecide: () => undefined,
    }),
  );
}

describe("AccessRequestCard", () => {
  it("shows each field of a pending configuration change by name, with both answers", () => {
    const markup = render({
      configuration: {
        operation: "addMcpUrl",
        name: "docs",
        url: "https://a.test/mcp",
      },
    });
    expect(markup).toContain("Connect to this MCP server");
    expect(markup).toContain("<dt");
    expect(markup).toContain("URL");
    expect(markup).toContain("https://a.test/mcp");
    expect(markup).toContain("Motivo do bot");
    expect(markup).toContain("Approve");
    expect(markup).toContain("Refuse");
  });

  it("shows the exact repository, revision and outgoing comment", () => {
    const markup = render({
      kind: "githubReview",
      githubReview: {
        repository: "demo/service",
        generation: "revision-guard",
        review: {
          number: 42,
          revision: { headSha: "expectedhead", baseSha: "expectedbase" },
          draft: {
            body: "<demo issue>",
            comments: [
              {
                path: "src/sample.rs",
                line: 7,
                side: "RIGHT",
                body: "Please add a test.",
              },
            ],
          },
        },
      },
    });
    expect(markup).toContain("demo/service #42");
    expect(markup).toContain("expectedhead");
    expect(markup).toContain("&lt;demo issue&gt;");
    expect(markup).toContain("src/sample.rs:7");
    expect(markup).toContain("Post review");
    expect(markup).not.toContain("revision-guard");
  });

  it("disables both answers while its decision is on its way, so it cannot be sent twice", () => {
    const markup = render(
      { configuration: { operation: "updateInstructions", instructions: "x" } },
      true,
    );
    expect(markup).toMatch(/<button[^>]*disabled[^>]*>Approve/);
    expect(markup).toMatch(/<button[^>]*disabled[^>]*>Refuse/);
  });

  it("shows the change as applied, with no answers, once it was approved", () => {
    const markup = render({
      state: "approved",
      configuration: { operation: "createBot", name: "Ana", instructions: "x" },
    });
    expect(markup).toContain("Change applied");
    expect(markup).not.toContain(">Approve<");
    expect(markup).toContain("Starts as a Claude bot");
  });

  it("shows a refused change as refused", () => {
    const markup = render({
      state: "denied",
      configuration: {
        operation: "addSkill",
        path: "/s",
        name: "s",
        digest: "d",
      },
    });
    expect(markup).toContain("Refused");
    expect(markup).not.toContain("Refuse<");
  });

  it("keeps the old look of a project request: its items as chips, and no field list", () => {
    const markup = render({ kind: "project", items: ["lynx"], repoId: "r1" });
    expect(markup).toContain(copy.bots.access.kinds.project);
    expect(markup).toContain("lynx");
    expect(markup).not.toContain("<dt");
  });
});
