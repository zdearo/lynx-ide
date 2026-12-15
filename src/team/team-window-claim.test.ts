import { describe, expect, it } from "vitest";

import { TEAM_DOCS_MEMBERS, TEAM_MEMBERS } from "@/team/team-fixtures";
import { teamMemberWindowClaim } from "@/team/team-window-claim";

describe("team member window claim", () => {
  it("uses the terminal when the agent has a session", () => {
    const member = TEAM_MEMBERS.find((entry) => entry.id === "login-tests");
    if (!member) throw new Error("the mock team has no session member");
    expect(teamMemberWindowClaim(member)).toEqual({
      kind: "terminal",
      id: "ended-login-tests",
    });
  });

  it("falls back to the worktree when the agent has no session yet", () => {
    const member = TEAM_MEMBERS.find((entry) => entry.id === "builder");
    if (!member) throw new Error("the mock team has no builder");
    expect(teamMemberWindowClaim(member)).toEqual({
      kind: "worktree",
      id: member.worktree,
    });
  });

  it("uses the bot id for a bot card", () => {
    const member = TEAM_DOCS_MEMBERS.find((entry) => entry.kind === "bot");
    if (!member || member.kind !== "bot")
      throw new Error("the docs team has no bot");
    expect(teamMemberWindowClaim(member)).toEqual({
      kind: "bot",
      id: member.botId,
    });
  });
});
