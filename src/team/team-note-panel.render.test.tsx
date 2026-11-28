import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";
import { TEAM_MEMBERS } from "@/team/team-fixtures";
import { TeamNotePanel } from "@/team/TeamNotePanel";

// The team store reads the mock flag from `window` when it loads, and this suite runs without a DOM.
vi.mock("@/dev/mock-mode", () => ({ isMockBackend: () => false }));

describe("TeamNotePanel with a sample note", () => {
  it("shows the note's text and its linked members, and no browser", () => {
    const builder = TEAM_MEMBERS.find((member) => member.id === "builder");
    if (!builder) throw new Error("the sample team has no builder");

    const html = renderToStaticMarkup(
      <TooltipProvider>
        <TeamNotePanel
          name="Recovery plan"
          body="Keep the original message."
          linked={[builder]}
        />
      </TooltipProvider>,
    );

    expect(html).toContain("Note Recovery plan");
    expect(html).toContain("Keep the original message.");
    expect(html).toContain("Linked members");
    expect(html).toContain(builder.role);
    expect(html).not.toContain("Browser");
  });

  it("says when no member is linked to the note", () => {
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <TeamNotePanel name="Scratch" body="" linked={[]} />
      </TooltipProvider>,
    );

    expect(html).toContain("This note is empty.");
    expect(html).toContain("No member is linked to this note.");
  });
});
