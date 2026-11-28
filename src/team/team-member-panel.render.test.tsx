import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";
import { TeamMemberPanel } from "@/team/TeamMemberPanel";
import { TEAM_MEMBERS, type TeamMember } from "@/team/team-fixtures";

// The team store reads the mock flag from `window` when it loads, and this suite runs without a DOM.
vi.mock("@/dev/mock-mode", () => ({ isMockBackend: () => false }));

describe("TeamMemberPanel with a sample member", () => {
  it("shows the status, the task, the terminal button and the last report", () => {
    const reviewer = TEAM_MEMBERS.find((member) => member.id === "reviewer");
    if (!reviewer) throw new Error("the sample team has no reviewer");
    // Only a member with an orchestrator above it has a task.
    const member: TeamMember = {
      ...reviewer,
      parentId: "lead",
      status: "needsYou",
      task: "Validate the recovery flow",
      lastMessage: {
        id: "turn-1",
        kind: "done",
        body: "Two recovery checks passed.",
        createdAt: 1,
      },
    };

    const html = renderToStaticMarkup(
      <TooltipProvider>
        <TeamMemberPanel member={member} queries={[]} roleOf={(id) => id} />
      </TooltipProvider>,
    );

    expect(html).toContain("Needs you");
    expect(html).toContain("Validate the recovery flow");
    expect(html).toContain("Open terminal");
    expect(html).toContain("Latest report");
    expect(html).toContain("Two recovery checks passed.");
    expect(html).not.toContain("Questions");
  });
});
