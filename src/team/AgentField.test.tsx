import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { useAgentCatalogStore } from "@/agents/agent-catalog-store";
import { AGENT_PRESETS_FIXTURE } from "@/dev/agent-presets-fixture";
import { AgentField } from "@/team/AgentField";
import { agentsOf } from "@/team/agent-options";
import { copy } from "@/ui-copy";

describe("AgentField", () => {
  it("shows only the loading line, with no agent and no id, while the presets have not loaded", () => {
    useAgentCatalogStore.setState({ presets: [] });
    const agents = agentsOf(useAgentCatalogStore.getState().presets);
    const markup = renderToStaticMarkup(
      createElement(AgentField, {
        agents,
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
        harness: "claude",
        onPick: () => {},
      }),
    );

    expect(markup).toContain("team-add-agent");
    expect(markup).not.toContain(copy.team.add.agentsLoading);
    expect(agents.map((agent) => agent.label)).toEqual([
      "Claude Code",
      "Codex",
      "OpenCode",
      "OMP",
    ]);
  });
});
