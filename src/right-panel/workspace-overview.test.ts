import { describe, expect, it } from "vitest";

import type { ChangedFile, QueryView } from "@/bindings";
import {
  latestActivityOf,
  lineTotalsOf,
  queriesOfMember,
} from "@/right-panel/workspace-overview";
import { TEAM_MEMBERS, type TeamMember } from "@/team/team-fixtures";

function memberNamed(id: string): TeamMember {
  const member = TEAM_MEMBERS.find((candidate) => candidate.id === id);
  if (!member) throw new Error(`the sample team has no ${id}`);
  return member;
}

function changedFile(
  path: string,
  lines: Pick<ChangedFile, "stagedLines" | "unstagedLines">,
): ChangedFile {
  return {
    path,
    originalPath: null,
    staged: null,
    unstaged: "modified",
    ...lines,
  };
}

function queryView(id: string, askerId: string, targetId: string): QueryView {
  return {
    query: {
      id,
      worktree: "/work/auth",
      askerId,
      targetId,
      state: "waiting",
      question: "Posso fechar?",
      answer: null,
      reportAsked: false,
      createdAt: 1,
      answeredAt: null,
    },
    display: "waiting",
  };
}

describe("the overview's numbers", () => {
  it("adds the staged and the unstaged lines, and skips a file with no count", () => {
    const files = [
      changedFile("src/a.ts", {
        stagedLines: { added: 3, removed: 1 },
        unstagedLines: { added: 2, removed: 0 },
      }),
      changedFile("src/b.ts", { stagedLines: null, unstagedLines: null }),
      changedFile("src/c.ts", {
        stagedLines: null,
        unstagedLines: { added: 5, removed: 4 },
      }),
    ];

    expect(lineTotalsOf(files)).toEqual({ added: 10, removed: 5 });
  });

  it("names the newest activity with a text, and no activity when none has one", () => {
    const lead = {
      ...memberNamed("lead"),
      activity: { text: "splitting", at: 100 },
    };
    const builder = {
      ...memberNamed("builder"),
      activity: { text: "finished recovery", at: 300, kind: "done" as const },
    };
    const silent = {
      ...memberNamed("reviewer"),
      activity: { text: "", at: 900 },
    };

    expect(latestActivityOf([lead, builder, silent])?.member.id).toBe(
      "builder",
    );
    expect(latestActivityOf([silent])).toBeNull();
  });

  it("gives a member the questions it asks or is asked, and no others", () => {
    const views = [
      queryView("a", "builder", "reviewer"),
      queryView("b", "lead", "tester"),
    ];

    expect(
      queriesOfMember(views, "reviewer").map(({ query }) => query.id),
    ).toEqual(["a"]);
    expect(
      queriesOfMember(views, "builder").map(({ query }) => query.id),
    ).toEqual(["a"]);
    expect(queriesOfMember(views, "researcher")).toEqual([]);
  });
});
