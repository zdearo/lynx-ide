import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";
import { NoteAgentContext, TeamNotePanel } from "@/team/TeamNotePanel";
import { TEAM_MEMBERS, type TeamAgent } from "@/team/team-fixtures";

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

  it("renders Markdown without loading images or running inline HTML", () => {
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <TeamNotePanel
          note={{
            worktree: "/project",
            name: "Review",
            body: "**Keep me** ![preview](https://example.invalid/photo.png) <script>alert(1)</script>",
          }}
        />
      </TooltipProvider>,
    );

    expect(html).toContain("<strong>Keep me</strong>");
    expect(html).toContain("<span>preview</span>");
    expect(html).not.toContain("<img");
    expect(html).not.toContain("<script");
  });

  it("offers managed agents, omits plain shell destinations, and keeps legacy links removable", () => {
    const note = { worktree: "/project", name: "Review", body: "Summary" };
    const agent = TEAM_MEMBERS.find(
      (member): member is TeamAgent =>
        member.kind === "agent" && member.parentId !== null,
    )!;
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <NoteAgentContext
          note={note}
          members={[
            {
              ...agent,
              worktree: note.worktree,
              id: "candidate",
              role: "Candidate",
            },
            {
              ...agent,
              worktree: note.worktree,
              id: "shell-linked",
              role: "Legacy shell",
              harness: null,
              sessionId: "shell-a",
            },
            {
              ...agent,
              worktree: note.worktree,
              id: "shell-hidden",
              role: "Plain shell",
              harness: null,
              sessionId: "shell-b",
            },
            {
              ...agent,
              worktree: "/other",
              id: "other",
              role: "Wrong worktree",
            },
          ]}
          links={[
            {
              worktree: note.worktree,
              note: note.name,
              memberId: "shell-linked",
            },
          ]}
        />
      </TooltipProvider>,
    );
    expect(html).toContain('role="combobox"');
    expect(html).toContain("Choose an agent");
    expect(html).toContain('aria-label="Unlink from Legacy shell"');
    expect(html).toContain("Not eligible for automatic task context");
    expect(html).not.toContain("Plain shell");
    expect(html).not.toContain("Wrong worktree");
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
