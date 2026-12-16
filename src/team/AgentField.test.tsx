import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { useAgentCatalogStore } from "@/agents/agent-catalog-store";
import { AGENT_PRESETS_FIXTURE } from "@/dev/agent-presets-fixture";
import { AgentField } from "@/team/AgentField";
import { agentsOf, nextAgentName } from "@/team/agent-options";
import { copy } from "@/ui-copy";

describe("AgentField", () => {
  it("keeps existing roles, reserving the next available name on this team", () => {
    expect(nextAgentName("Codex", [])).toBe("Codex");
    expect(
      nextAgentName("Codex", [
        { role: " codex " },
        { role: "Codex 2" },
        { role: "Codex 4" },
      ]),
    ).toBe("Codex 3");
  });
  it("shows only the loading line, with no agent and no id, while the presets have not loaded", () => {
    useAgentCatalogStore.setState({ presets: [] });
    const agents = agentsOf(useAgentCatalogStore.getState().presets);
    const markup = renderToStaticMarkup(
      createElement(AgentField, {
        agents,
        available: null,
        harness: undefined,
        onPick: () => {},
      }),
    );

    expect(markup).toContain(copy.team.add.agentsLoading);
    expect(markup).not.toContain("team-add-agent");
    expect(markup).not.toMatch(/claude|codex|opencode|omp/i);
  });

  it("lists each agent by its name once the presets have loaded", () => {
    const agents = agentsOf(AGENT_PRESETS_FIXTURE);
    const markup = renderToStaticMarkup(
      createElement(AgentField, {
        agents,
        available: ["claude", "codex"],
        harness: "claude",
        onPick: () => {},
      }),
    );

    expect(markup).toContain("team-add-agent");
    expect(markup).not.toContain(copy.team.add.agentsLoading);
    expect(markup.match(/disabled=""/g)).toHaveLength(2);
    expect(markup.match(/aria-pressed="true"/g)).toHaveLength(1);
    expect(markup).not.toContain("<select");
    expect(markup).toContain(copy.team.add.unavailable);
    expect(agents.map((agent) => agent.label)).toEqual([
      "Claude Code",
      "Codex",
      "OpenCode",
      "OMP",
    ]);
  });
});
