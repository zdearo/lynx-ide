import { describe, expect, it } from "vitest";

import {
  linkCandidates,
  linkedMemberIds,
  type NoteLink,
} from "@/team/team-note-links";

const links: NoteLink[] = [
  { worktree: "/repo", note: "plano", memberId: "writer" },
  { worktree: "/repo", note: "plano", memberId: "reviewer" },
  { worktree: "/repo", note: "guia", memberId: "writer" },
  { worktree: "/outro", note: "plano", memberId: "docs" },
];

describe("linkedMemberIds", () => {
  it("lists the members of one note in its own worktree", () => {
    expect(linkedMemberIds(links, "/repo", "plano")).toEqual([
      "writer",
      "reviewer",
    ]);
  });

  it("a note of another worktree with the same name is not the same note", () => {
    expect(linkedMemberIds(links, "/outro", "plano")).toEqual(["docs"]);
    expect(linkedMemberIds(links, "/repo", "outro")).toEqual([]);
  });
});

describe("linkCandidates", () => {
  const members = [
    { id: "lead", worktree: "/repo" },
    { id: "writer", worktree: "/repo" },
    { id: "docs", worktree: "/outro" },
    { id: "bot", worktree: "/repo" },
  ];

  it("offers the members of the worktree that are not linked yet, bots included", () => {
    expect(
      linkCandidates(members, "/repo", ["writer"]).map((member) => member.id),
    ).toEqual(["lead", "bot"]);
  });

  it("offers nothing when every member is linked", () => {
    expect(linkCandidates(members, "/outro", ["docs"])).toEqual([]);
  });
});
