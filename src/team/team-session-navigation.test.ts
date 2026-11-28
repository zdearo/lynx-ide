import { beforeEach, describe, expect, it, vi } from "vitest";

import { commands } from "@/bindings";
import { useEditorStore } from "@/editor/editor-store";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import type { TeamAgent } from "@/team/team-fixtures";
import { useTeamStore } from "@/team/team-store";
import { startTerminal } from "@/terminal/terminal-actions";
import { useTerminalStore } from "@/terminal/terminal-store";
import { ok, session } from "@/test-support";
import { useWorkspaceStore } from "@/workspace/workspace-store";

vi.mock("@/bindings", () => ({ commands: { createTerminal: vi.fn() } }));
vi.mock("@/dev/mock-mode", () => ({ isMockBackend: () => false }));

const WT = "/work/api";
const member = {
  id: "node",
  kind: "agent",
  sessionId: "t1",
  worktree: WT,
} as TeamAgent;

beforeEach(() => {
  vi.resetAllMocks();
  useTerminalStore.setState({ sessions: [], activeByWorktree: {} });
  useTeamStore.setState({ members: [member], openIds: [], selectedId: null });
  useWorkspaceStore.setState({ selectedWorktreePath: WT });
  useEditorStore.setState({ active: { [WT]: "file" } });
  useRightPanelStore.getState().expandSection("changes");
});

describe("opening a session on the canvas", () => {
  it("keeps the review visible when a session starts in the background", () => {
    useTerminalStore.getState().added(session("worker", WT));

    expect(useRightPanelStore.getState().expandedSection).toBe("changes");
    expect(useTeamStore.getState().openIds).toEqual([]);
  });

  it("takes the person to the node when they start a session", async () => {
    vi.mocked(commands.createTerminal).mockResolvedValue(ok(session("t1", WT)));

    await expect(startTerminal(WT, null)).resolves.toBe(true);

    expect(useEditorStore.getState().active[WT]).toBeNull();
    expect(useRightPanelStore.getState().expandedSection).toBeNull();
    expect(useTeamStore.getState().selectedId).toBe("node");
    expect(useTeamStore.getState().openIds).toEqual(["node"]);
  });
});
