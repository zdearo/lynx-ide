import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";
import { TeamNotePanel } from "@/team/TeamNotePanel";

// The team store reads the mock flag from `window` when it loads, and this suite runs without a DOM.
vi.mock("@/dev/mock-mode", () => ({ isMockBackend: () => false }));

describe("TeamNotePanel with a sample note", () => {
  it("shows the note's text and the edit action", () => {
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <TeamNotePanel
          note={{
            worktree: "/project",
            name: "Recovery plan",
            body: "Keep the original message.",
          }}
        />
      </TooltipProvider>,
    );

    expect(html).toContain("Note Recovery plan");
    expect(html).toContain("Keep the original message.");
    expect(html).toContain('aria-label="Edit note"');
    expect(html).not.toContain("Linked members");
    expect(html).not.toContain("Browser");
  });

  it("says when the note is empty", () => {
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <TeamNotePanel
          note={{ worktree: "/project", name: "Scratch", body: "" }}
        />
      </TooltipProvider>,
    );

    expect(html).toContain("This note is empty.");
  });
});
