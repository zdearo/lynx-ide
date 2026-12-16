import { expect, it } from "vitest";
import type { TerminalInfo } from "@/bindings";
import { TEAM_MEMBERS } from "@/team/team-fixtures";
import {
  canLinkEmulatorMember,
  emulatorMemberLinks,
  isEmulatorSessionLinkable,
} from "./team-emulator";

const base = TEAM_MEMBERS.find((entry) => entry.kind === "agent");
if (!base) throw new Error("missing agent fixture");
const agent = { ...base, sessionId: "live", harness: "codex" as const };
const worktree = agent.worktree;
const terminal: TerminalInfo = {
  id: "live",
  worktreePath: worktree,
  command: "codex",
  shell: "sh",
  running: true,
  hibernated: false,
  exitCode: null,
  startedAt: 0,
  harness: "codex",
  agentStatus: null,
  restorable: false,
  title: null,
};

it("only links a running agent in the same local worktree", () => {
  expect(canLinkEmulatorMember(agent, worktree, [terminal])).toBe(true);
  for (const overrides of [
    { running: false },
    { harness: null },
    { worktreePath: "/elsewhere" },
  ]) {
    expect(
      canLinkEmulatorMember(agent, worktree, [{ ...terminal, ...overrides }]),
    ).toBe(false);
  }
  expect(isEmulatorSessionLinkable({ state: "disconnected" })).toBe(false);
  expect(isEmulatorSessionLinkable({ state: "suspended" })).toBe(true);
});

it("drops duplicate links and missing members from the canvas", () => {
  const edge = { sessionId: "device", memberId: agent.id };
  expect(
    emulatorMemberLinks(
      [edge, edge, { ...edge, memberId: "stale" }],
      [agent],
      worktree,
      [terminal],
    ),
  ).toEqual([{ sessionId: "device", member: agent }]);
});
