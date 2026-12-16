import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { toast } from "sonner";

import type { TeamSnapshot, TerminalInfo } from "@/bindings";
import { useAgentCatalogStore } from "@/agents/agent-catalog-store";
import { AGENT_PRESETS_FIXTURE } from "@/dev/agent-presets-fixture";
import { IpcRequestError } from "@/lib/ipc-result";
import type { TeamStatus, WorkerState } from "@/team/team-fixtures";
import { onTeamChanged, teamBackend } from "@/team/team-backend";
import {
  membersNow,
  statusOfSession,
  statusOfWorker,
} from "@/team/member-session";
import {
  isNoteOnMap,
  membersOfWorktree,
  shouldFollowTerminalOpen,
  useTeamStore,
  watchTeam,
} from "@/team/team-store";
import { agentLine, requestCloseTerminal } from "@/terminal/terminal-actions";
import { useTerminalStore } from "@/terminal/terminal-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { copy } from "@/ui-copy";

vi.mock("sonner", () => ({ toast: { error: vi.fn() } }));
// The mock backend's live fields are not under test here: the store runs as the real app does.
vi.mock("@/dev/mock-mode", () => ({ isMockBackend: () => false }));
vi.mock("@/team/team-backend", () => ({
  teamBackend: {
    snapshot: vi.fn(),
    addMember: vi.fn(),
    setParent: vi.fn(),
    setOrchestrator: vi.fn(),
    dismissMember: vi.fn(),
    setLinked: vi.fn(),
    setExpanded: vi.fn(),
  },
  onTeamChanged: vi.fn(),
}));
// The terminal is the session store's: a fake that records what the team asks of it.
const terminal = vi.hoisted(() => ({
  create: vi.fn(),
  close: vi.fn(),
  setActive: vi.fn(),
  requestFocus: vi.fn(),
  sessions: [] as TerminalInfo[],
}));
vi.mock("@/terminal/terminal-store", () => ({
  useTerminalStore: { getState: () => terminal, subscribe: vi.fn() },
}));
vi.mock("@/terminal/terminal-actions", () => ({
  agentLine: vi.fn(),
  requestCloseTerminal: vi.fn(),
}));

const api = vi.mocked(teamBackend);
const initialState = useTeamStore.getState();

const AUTH = "/work/auth";
const DOCS = "/work/docs";

const snapshot = (overrides: Partial<TeamSnapshot> = {}): TeamSnapshot => ({
  members: [
    {
      id: "lead",
      worktree: AUTH,
      kind: "agent",
      role: "Lead",
      harness: "claude",
      botId: null,
      parentId: null,
      orchestrator: true,
      task: "",
      acceptance: "",
      taskState: null,
      dependsOn: [],
      executionWorktree: null,
      dispatchState: null,
      sessionId: null,
      workerState: null,
      expanded: false,
      lastMessage: null,
    },
    {
      id: "builder",
      worktree: AUTH,
      kind: "agent",
      role: "Builder",
      harness: "codex",
      botId: null,
      parentId: "lead",
      orchestrator: true,
      task: "login form",
      acceptance: "The form submits.",
      taskState: null,
      dependsOn: [],
      executionWorktree: null,
      dispatchState: null,
      sessionId: null,
      workerState: null,
      expanded: false,
      lastMessage: null,
    },
    {
      id: "reviewer",
      worktree: AUTH,
      kind: "agent",
      role: "Reviewer",
      harness: "claude",
      botId: null,
      parentId: null,
      orchestrator: false,
      task: "",
      acceptance: "",
      taskState: null,
      dependsOn: [],
      executionWorktree: null,
      dispatchState: null,
      sessionId: null,
      workerState: null,
      expanded: false,
      lastMessage: null,
    },
    {
      id: "docs-lead",
      worktree: DOCS,
      kind: "bot",
      role: "Lead",
      harness: null,
      botId: "lead",
      parentId: null,
      orchestrator: true,
      task: "",
      acceptance: "",
      taskState: null,
      dependsOn: [],
      executionWorktree: null,
      dispatchState: null,
      sessionId: null,
      workerState: null,
      expanded: false,
      lastMessage: null,
    },
  ],
  pairs: [{ a: "builder", b: "reviewer" }],
  notes: [],
  noteLinks: [],
  ...overrides,
});

/** A terminal session as the store lists it: a Claude agent in the selected worktree, running. */
const session = (
  id: string,
  overrides: Partial<TerminalInfo> = {},
): TerminalInfo => ({
  id,
  worktreePath: AUTH,
  command: "claude",
  shell: "zsh",
  running: true,
  hibernated: false,
  exitCode: null,
  startedAt: 0,
  harness: "claude",
  agentStatus: "idle",
  restorable: false,
  title: null,
  ...overrides,
});

const store = () => useTeamStore.getState();
const member = (id: string) => store().members.find((m) => m.id === id);

/** Loads the team the backend would send, as the Team view does on open. */
async function loadTeam(team: TeamSnapshot = snapshot()) {
  api.snapshot.mockResolvedValue(team);
  await store().load();
}

const refused = (message: string) =>
  new IpcRequestError({ kind: "teamRefused", message });

/** The default team with the given members' branches open, as the backend flags them. */
const withExpanded = (ids: string[]): TeamSnapshot => {
  const base = snapshot();
  return {
    ...base,
    members: base.members.map((member) => ({
      ...member,
      expanded: ids.includes(member.id),
    })),
  };
};

beforeEach(() => {
  vi.resetAllMocks();
  terminal.sessions = [];
  useTeamStore.setState(initialState, true);
  useWorkspaceStore.setState({ selectedWorktreePath: null });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("team load", () => {
  it("shows the members and lines the backend sends, each in its worktree", async () => {
    await loadTeam();

    expect(store()).toMatchObject({
      loaded: true,
      pairs: [{ from: "builder", to: "reviewer" }],
    });
    expect(member("lead")).toMatchObject({ worktree: AUTH });
    expect(member("builder")).toMatchObject({
      kind: "agent",
      harness: "codex",
      parentId: "lead",
      status: "idle",
      output: [],
    });
    expect(member("docs-lead")).toMatchObject({ kind: "bot", botId: "lead" });
  });

  it("gives the members of one worktree, and none with no worktree selected", async () => {
    await loadTeam();

    const ids = (worktree: string | null) =>
      membersOfWorktree(store().members, worktree).map((m) => m.id);
    expect(ids(AUTH)).toEqual(["lead", "builder", "reviewer"]);
    expect(ids(DOCS)).toEqual(["docs-lead"]);
    expect(ids(null)).toEqual([]);
  });

  it("takes a member's activity from its newest message, with the message's kind", async () => {
    const team = snapshot();
    team.members[0] = {
      ...team.members[0],
      lastMessage: {
        id: "message-1",
        kind: "needsYou",
        body: "pick a branch",
        createdAt: 1_700,
      },
    };
    await loadTeam(team);

    expect(member("lead")?.activity).toEqual({
      text: "pick a branch",
      at: 1_700,
      kind: "needsYou",
    });
    expect(member("builder")?.activity).toEqual({ text: "", at: 0 });
  });

  it("keeps the team's notes from the snapshot", async () => {
    const notes = [{ worktree: AUTH, name: "plan", body: "step 1" }];
    await loadTeam(snapshot({ notes }));

    expect(store().notes).toEqual(notes);
  });

  it("drops a read that a newer read overtakes", async () => {
    let finishOlder: (team: TeamSnapshot) => void = () => {};
    api.snapshot
      .mockReturnValueOnce(
        new Promise<TeamSnapshot>((resolve) => {
          finishOlder = resolve;
        }),
      )
      .mockResolvedValueOnce(snapshot({ members: [], pairs: [] }));

    const older = store().load();
    await store().load();
    finishOlder(snapshot());
    await older;

    expect(store().members).toEqual([]);
  });

  it("shows a message and keeps the screen when the backend cannot send the team", async () => {
    api.snapshot.mockRejectedValue(new Error("the database is locked"));

    await store().load();

    expect(store().loaded).toBe(false);
    expect(toast.error).toHaveBeenCalledWith(copy.team.loadFailed, {
      description: "the database is locked",
    });
  });

  it("refuses a bot the backend sends with no bot id, rather than guessing one", async () => {
    await loadTeam(
      snapshot({
        members: [
          { ...snapshot().members[0], kind: "bot", harness: null, botId: null },
        ],
      }),
    );

    expect(store().loaded).toBe(false);
    expect(toast.error).toHaveBeenCalled();
  });

  it("keeps an agent the orchestrator added with no harness yet: it has not started a worker", async () => {
    await loadTeam(
      snapshot({
        members: [
          {
            ...snapshot().members[0],
            harness: null,
            taskState: "pending",
            dependsOn: [],
          },
        ],
      }),
    );

    expect(store().loaded).toBe(true);
    expect(store().members[0]).toMatchObject({
      kind: "agent",
      harness: null,
      taskState: "pending",
    });
  });

  it("reads the team again when the backend says it changed, until the view closes", async () => {
    let handler: () => void = () => {};
    const stop = vi.fn();
    vi.mocked(onTeamChanged).mockImplementation((next) => {
      handler = next;
      return stop;
    });
    api.snapshot.mockResolvedValue(snapshot());

    expect(watchTeam()).toBe(stop);
    await vi.waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(1));

    handler();
    await vi.waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(2));
  });

  it("keeps the member objects and the list itself when a read changes nothing", async () => {
    await loadTeam();
    const before = store().members;
    const builder = member("builder");

    await loadTeam();

    expect(store().members).toBe(before);
    expect(member("builder")).toBe(builder);
  });

  it("gives a new object only to the member whose content changed", async () => {
    await loadTeam();
    const before = store().members;
    const team = snapshot();
    team.members[1] = { ...team.members[1], task: "signup form" };

    await loadTeam(team);

    expect(member("builder")).toMatchObject({ task: "signup form" });
    expect(member("builder")).not.toBe(before[1]);
    expect(member("lead")).toBe(before[0]);
  });
});

describe("team layout", () => {
  it("keeps the extra rows at zero or more", () => {
    store().setExtraRows("builder", 2);
    expect(store().extraRows.builder).toBe(2);
    store().setExtraRows("builder", -4);
    expect(store().extraRows.builder).toBe(0);
  });
});

describe("team changes", () => {
  beforeEach(async () => {
    await loadTeam();
    useWorkspaceStore.setState({ selectedWorktreePath: AUTH });
    vi.mocked(agentLine).mockResolvedValue("claude");
    terminal.create.mockResolvedValue({ id: "s1" });
  });

  it("shows the backend's message for a refused change, and changes nothing", async () => {
    api.setParent.mockRejectedValue(
      refused("an orchestrator cannot answer to one of its own members"),
    );

    await store().setParent("lead", "builder");

    expect(api.setParent).toHaveBeenCalledWith("lead", "builder");
    expect(toast.error).toHaveBeenCalledWith(copy.team.changeRefused, {
      description: "an orchestrator cannot answer to one of its own members",
    });
    expect(store().expanded).not.toContain("builder");
    expect(member("lead")?.parentId).toBeNull();
  });

  it("opens a shut new orchestrator through the backend once it accepts the member", async () => {
    api.setParent.mockResolvedValue(null);
    api.setExpanded.mockResolvedValue(null);

    await store().setParent("reviewer", "builder");

    expect(api.setExpanded).toHaveBeenCalledWith("builder", true);
    expect(store().extraRows.reviewer).toBe(0);
  });

  it("does not ask for a new orchestrator that is already open", async () => {
    await loadTeam(withExpanded(["builder"]));
    api.setParent.mockResolvedValue(null);

    await store().setParent("reviewer", "builder");

    expect(api.setExpanded).not.toHaveBeenCalled();
  });

  it("forgets a dismissed member that was picked", async () => {
    api.dismissMember.mockResolvedValue(null);
    store().select("builder");

    await store().dismiss("builder");

    expect(api.dismissMember).toHaveBeenCalledWith("builder");
    expect(store().selectedId).toBeNull();
  });

  it("sends a line change with both ends and the flag", async () => {
    api.setLinked.mockResolvedValue(null);

    await store().setLinked("reviewer", "lead", true);

    expect(api.setLinked).toHaveBeenCalledWith("reviewer", "lead", true);
  });

  it("turns an orchestrator off and on through the backend", async () => {
    api.setOrchestrator.mockResolvedValue(null);

    await store().setOrchestrator("builder", false);

    expect(api.setOrchestrator).toHaveBeenCalledWith("builder", false);
  });

  it("adds a member, picks it and opens its parent", async () => {
    api.addMember.mockResolvedValue({
      ...snapshot().members[2],
      id: "scout",
      role: "Scout",
      parentId: "lead",
    });
    store().setAddOpen(true);

    const added = await store().addMember({
      kind: "agent",
      role: "Scout",
      harness: "claude",
      parentId: "lead",
      orchestrator: false,
    });

    expect(added).toBe(true);
    // No task is sent: the orchestrator gives it later.
    expect(api.addMember).toHaveBeenCalledWith(
      expect.objectContaining({
        role: "Scout",
        parentId: "lead",
        task: "",
        worktree: AUTH,
      }),
    );
    expect(store()).toMatchObject({ selectedId: "scout", addOpen: false });
    expect(api.setExpanded).toHaveBeenCalledWith("lead", true);
  });

  it("keeps the dialog open when the backend refuses a member", async () => {
    api.addMember.mockRejectedValue(
      refused("only an orchestrator can have members under it"),
    );

    const added = await store().addMember({
      kind: "agent",
      role: "Scout",
      harness: "claude",
      parentId: "reviewer",
      orchestrator: false,
    });

    expect(added).toBe(false);
    expect(toast.error).toHaveBeenCalledWith(copy.team.changeRefused, {
      description: "only an orchestrator can have members under it",
    });
    expect(store().selectedId).toBeNull();
  });
});

describe("team expansion", () => {
  it("opens the members the backend flags as expanded, and no others", async () => {
    await loadTeam(withExpanded(["lead"]));

    expect(store().expanded).toEqual(["lead"]);
  });

  it("asks the backend to open a shut member, and shows nothing until the team is read again", async () => {
    await loadTeam();
    api.setExpanded.mockResolvedValue(null);

    await store().toggle("builder");

    expect(api.setExpanded).toHaveBeenCalledWith("builder", true);
    expect(store().expanded).toEqual([]);
  });

  it("asks the backend to shut an open member, and keeps it open until the team is read", async () => {
    await loadTeam(withExpanded(["lead"]));
    api.setExpanded.mockResolvedValue(null);

    await store().toggle("lead");

    expect(api.setExpanded).toHaveBeenCalledWith("lead", false);
    expect(store().expanded).toEqual(["lead"]);
  });

  it("shows the flag the backend sends back, once the team is read again", async () => {
    await loadTeam();
    api.setExpanded.mockResolvedValue(null);
    await store().toggle("builder");

    await loadTeam(withExpanded(["builder"]));

    expect(store().expanded).toEqual(["builder"]);
  });

  it("shows the backend's message for a refused toggle, and leaves the member as it was", async () => {
    await loadTeam();
    api.setExpanded.mockRejectedValue(refused("no member with id builder"));

    await store().toggle("builder");

    expect(toast.error).toHaveBeenCalledWith(copy.team.changeRefused, {
      description: "no member with id builder",
    });
    expect(store().expanded).toEqual([]);
  });

  it("clears the pick when collapsing its parent hides it", async () => {
    await loadTeam(withExpanded(["lead"]));
    store().select("builder");
    api.setExpanded.mockResolvedValue(null);

    await store().toggle("lead");

    expect(api.setExpanded).toHaveBeenCalledWith("lead", false);
    expect(store().selectedId).toBeNull();
  });

  it("keeps the pick when a collapse hides nothing picked, or the backend refuses it", async () => {
    await loadTeam(withExpanded(["lead", "builder"]));
    store().select("reviewer");
    api.setExpanded.mockResolvedValue(null);
    await store().toggle("builder");
    expect(store().selectedId).toBe("reviewer");

    store().select("builder");
    api.setExpanded.mockRejectedValue(refused("no member with id lead"));
    await store().toggle("lead");
    expect(store().selectedId).toBe("builder");
  });
});

describe("team sessions", () => {
  // The editor and Team both subscribe during module initialization, in either order.
  const subscribers = vi
    .mocked(useTerminalStore.subscribe)
    .mock.calls.map(([listener]) => listener);
  const onTerminalChange = (
    ...args: Parameters<(typeof subscribers)[number]>
  ) => {
    for (const listener of subscribers) listener(...args);
  };

  beforeEach(async () => {
    await loadTeam();
    useWorkspaceStore.setState({ selectedWorktreePath: AUTH });
    vi.mocked(agentLine).mockResolvedValue("claude");
    terminal.create.mockResolvedValue({ id: "s1" });
  });

  /** The team the backend sends, with the given agents running in sessions in the selected worktree. */
  function teamWithSessions(
    sessions: Record<string, string>,
    members = snapshot().members,
  ): TeamSnapshot {
    return {
      ...snapshot(),
      members: members.map((member) =>
        member.id in sessions
          ? {
              ...member,
              worktree: AUTH,
              sessionId: sessions[member.id],
            }
          : member,
      ),
    };
  }
  const agentDraft = {
    kind: "agent" as const,
    role: "Scout",
    harness: "claude" as const,
    parentId: "lead",
    orchestrator: false,
    task: "check it",
    acceptance: "",
  };

  /** The member as its card draws it now: its status read from its worker or session. */
  const shown = (id: string) =>
    membersNow(store().members, terminal.sessions).find((m) => m.id === id);

  describe("the backend makes a member for a session", () => {
    it("does not add a member when a terminal appears: the backend already made it", () => {
      onTerminalChange(
        { sessions: [session("a1")] } as never,
        { sessions: [] } as never,
      );

      expect(api.addMember).not.toHaveBeenCalled();
    });

    it("does not add a member when a terminal is closed, and keeps the member the backend dismissed", () => {
      onTerminalChange(
        { sessions: [] } as never,
        { sessions: [session("a1")] } as never,
      );

      expect(api.dismissMember).not.toHaveBeenCalled();
      expect(api.addMember).not.toHaveBeenCalled();
    });
  });

  describe("the status comes from the session when the card is drawn", () => {
    it("keeps the status the backend sent, and reads the session's status when drawn", async () => {
      terminal.sessions = [session("s1", { agentStatus: "working" })];
      await loadTeam(teamWithSessions({ builder: "s1" }));

      expect(member("builder")?.status).toBe("idle");
      expect(shown("builder")?.status).toBe("working");
    });

    it("follows the terminal as it changes, and the store never copies it", async () => {
      terminal.sessions = [session("s1", { agentStatus: "working" })];
      await loadTeam(teamWithSessions({ builder: "s1" }));

      terminal.sessions = [session("s1", { agentStatus: "needsYou" })];
      onTerminalChange(
        { sessions: terminal.sessions } as never,
        { sessions: [session("s1", { agentStatus: "working" })] } as never,
      );

      expect(shown("builder")?.status).toBe("needsYou");
      expect(member("builder")?.status).toBe("idle");
    });

    it("shows closed for an agent whose session is gone, and idle for one with no session", async () => {
      terminal.sessions = [];
      await loadTeam(teamWithSessions({ builder: "s9" }));

      expect(shown("builder")?.status).toBe("closed");
      expect(shown("reviewer")?.status).toBe("idle");
    });

    it("shows a worker's card from its worker state, not from its session", async () => {
      terminal.sessions = [session("s1", { agentStatus: "needsYou" })];
      await loadTeam(workerTeam("failed"));

      expect(shown("builder")?.status).toBe("failed");
    });

    it("shows approval needed for a running SSH worker without finishing its task", async () => {
      const worktreePath = "lynx-ssh://worktree";
      terminal.sessions = [
        session("s1", { worktreePath, agentStatus: "needsYou" }),
      ];
      await loadTeam(workerTeam("running"));
      expect(shown("builder")?.status).toBe("needsYou");

      terminal.sessions = [
        session("s1", { worktreePath, agentStatus: "idle" }),
      ];
      expect(shown("builder")?.status).toBe("working");

      await loadTeam(workerTeam("done"));
      expect(shown("builder")?.status).toBe("done");
    });

    it.each<[string, TerminalInfo | undefined, TeamStatus]>([
      ["working", session("s", { agentStatus: "working" }), "working"],
      ["needs you", session("s", { agentStatus: "needsYou" }), "needsYou"],
      ["done", session("s", { agentStatus: "done" }), "done"],
      ["idle when the agent reports nothing", session("s"), "idle"],
      [
        "closed once the program has ended",
        session("s", { running: false, exitCode: 0 }),
        "closed",
      ],
      [
        "disconnected for an attachable SSH terminal",
        session("s", {
          running: false,
          restorable: true,
          worktreePath: "lynx-ssh://worktree",
        }),
        "disconnected",
      ],
      ["closed when the session is gone", undefined, "closed"],
    ])("maps a session to a card's status: %s", (_name, input, status) => {
      expect(statusOfSession(input)).toBe(status);
    });

    it.each<[WorkerState, TeamStatus]>([
      ["running", "working"],
      ["done", "done"],
      ["failed", "failed"],
      ["stopped", "closed"],
    ])("maps a worker in state %s to a card's status %s", (state, status) => {
      expect(statusOfWorker(state)).toBe(status);
    });

    it("returns the same members when no status changed, so the canvas keeps its layout", async () => {
      terminal.sessions = [session("s1", { agentStatus: "idle" })];
      await loadTeam(teamWithSessions({ builder: "s1" }));
      const members = store().members;

      expect(membersNow(members, terminal.sessions)).toBe(members);
    });
  });

  // A team whose builder is a worker in the given state. It keeps its session, as a worker does.
  function workerTeam(workerState: string | null): TeamSnapshot {
    const team = teamWithSessions({ builder: "s1" });
    return {
      ...team,
      members: team.members.map((member) =>
        member.id === "builder" ? { ...member, workerState } : member,
      ),
    };
  }

  describe("a worker's process", () => {
    it("reads the team again when a worker's process ends, so its card follows the backend", async () => {
      terminal.sessions = [session("s1")];
      await loadTeam(workerTeam("running"));
      api.snapshot.mockClear();

      onTerminalChange(
        { sessions: [session("s1", { running: false })] } as never,
        { sessions: [session("s1")] } as never,
      );

      expect(api.snapshot).toHaveBeenCalledTimes(1);
    });

    it("does not read the team again for an agent that is not a worker", async () => {
      terminal.sessions = [session("s1")];
      await loadTeam(teamWithSessions({ builder: "s1" }));
      api.snapshot.mockClear();

      onTerminalChange(
        { sessions: [session("s1", { running: false })] } as never,
        { sessions: [session("s1")] } as never,
      );

      expect(api.snapshot).not.toHaveBeenCalled();
    });
  });

  describe("adding an agent", () => {
    it("adds the agent member first, then starts its session as that member's", async () => {
      api.addMember.mockResolvedValue({
        ...snapshot().members[2],
        id: "scout",
        role: "Scout",
        worktree: AUTH,
        sessionId: null,
      });

      expect(await store().addMember(agentDraft)).toBe(true);

      expect(agentLine).toHaveBeenCalledWith("claude");
      expect(api.addMember).toHaveBeenCalledWith(
        expect.objectContaining({
          role: "Scout",
          worktree: AUTH,
          sessionId: null,
        }),
      );
      expect(terminal.create).toHaveBeenCalledWith(AUTH, "claude", "scout");
      expect(api.dismissMember).not.toHaveBeenCalled();
    });

    it("starts a remote member on the selected host without inheriting local CLI flags", async () => {
      const remote = "lynx-ssh://my-server";
      useWorkspaceStore.setState({ selectedWorktreePath: remote });
      const initial = useAgentCatalogStore.getState().presets;
      useAgentCatalogStore.setState({ presets: [...AGENT_PRESETS_FIXTURE] });
      try {
        api.addMember.mockResolvedValue({
          ...snapshot().members[2],
          worktree: remote,
          id: "remote-scout",
        });
        expect(await store().addMember({ ...agentDraft, parentId: null })).toBe(
          true,
        );
        expect(agentLine).not.toHaveBeenCalled();
        expect(terminal.create).toHaveBeenCalledWith(
          remote,
          "claude",
          "remote-scout",
        );
      } finally {
        useAgentCatalogStore.setState({ presets: initial });
      }
    });

    it("only jumps to a bot already present on this worktree and opens its chat once", () => {
      const centerMember = vi.fn();
      useTeamStore.setState({
        centerMember,
        addOpen: true,
        editingAgentId: "builder",
      });
      store().goToBot("docs-lead");
      expect(store().addOpen).toBe(true);
      expect(centerMember).not.toHaveBeenCalled();
      useWorkspaceStore.setState({ selectedWorktreePath: DOCS });
      expect(store().addOpen).toBe(false);
      expect(store().editingAgentId).toBeNull();
      store().setAddOpen(true);
      store().goToBot("docs-lead");
      store().goToBot("docs-lead");
      expect(store().selectedId).toBe("docs-lead");
      expect(store().openIds).toEqual(["docs-lead"]);
      expect(centerMember).toHaveBeenCalledWith("docs-lead");
      expect(api.addMember).not.toHaveBeenCalled();
      expect(terminal.create).not.toHaveBeenCalled();
    });

    it("starts no session when the team refuses the member", async () => {
      api.addMember.mockRejectedValue(
        refused("an orchestrator cannot answer to one of its own members"),
      );
      store().setAddOpen(true);

      expect(await store().addMember(agentDraft)).toBe(false);

      expect(terminal.create).not.toHaveBeenCalled();
      expect(toast.error).toHaveBeenCalledWith(copy.team.changeRefused, {
        description: "an orchestrator cannot answer to one of its own members",
      });
      expect(store().addOpen).toBe(true);
    });

    it("dismisses the member again when its agent does not start", async () => {
      api.addMember.mockResolvedValue({
        ...snapshot().members[2],
        id: "scout",
        worktree: AUTH,
      });
      api.dismissMember.mockResolvedValue(null);
      terminal.create.mockRejectedValue(new Error("no shell"));

      expect(await store().addMember(agentDraft)).toBe(false);

      expect(api.dismissMember).toHaveBeenCalledWith("scout");
    });

    it("refuses an agent when no worktree is selected, and changes nothing", async () => {
      useWorkspaceStore.setState({ selectedWorktreePath: null });

      expect(await store().addMember(agentDraft)).toBe(false);

      expect(toast.error).toHaveBeenCalledWith(copy.team.add.noWorktree);
      expect(terminal.create).not.toHaveBeenCalled();
      expect(api.addMember).not.toHaveBeenCalled();
      expect(store().addOpen).toBe(false);
    });

    it("adds a bot to the selected worktree's team, with no session, and starts no terminal", async () => {
      api.addMember.mockResolvedValue({
        ...snapshot().members[3],
        id: "auth-lead",
        worktree: AUTH,
      });

      expect(
        await store().addMember({ kind: "bot", botId: "lead", role: "Lead" }),
      ).toBe(true);

      expect(api.addMember).toHaveBeenCalledWith({
        kind: "bot",
        botId: "lead",
        role: "Lead",
        worktree: AUTH,
      });
      expect(store().openIds).toEqual(["auth-lead"]);
      expect(terminal.create).not.toHaveBeenCalled();
    });
  });

  describe("dismissing a member", () => {
    it("asks about a running terminal first, and closing it is what dismisses the member", async () => {
      await loadTeam(teamWithSessions({ builder: "s1" }));
      terminal.sessions = [session("s1")];

      await store().dismiss("builder");

      expect(requestCloseTerminal).toHaveBeenCalledWith("s1");
      expect(api.dismissMember).not.toHaveBeenCalled();
    });

    it("dismisses a member with no terminal through the team, which closes nothing itself", async () => {
      await loadTeam(teamWithSessions({ builder: "s1" }));
      terminal.sessions = [];
      api.dismissMember.mockResolvedValue("s1");

      await store().dismiss("builder");

      expect(api.dismissMember).toHaveBeenCalledWith("builder");
      expect(requestCloseTerminal).not.toHaveBeenCalled();
      expect(terminal.close).not.toHaveBeenCalled();
    });

    it("keeps the member when the backend refuses the dismissal", async () => {
      await loadTeam(teamWithSessions({ builder: "s1" }));
      terminal.sessions = [];
      api.dismissMember.mockRejectedValue(refused("the member is busy"));

      await store().dismiss("builder");

      expect(toast.error).toHaveBeenCalledWith(copy.team.changeRefused, {
        description: "the member is busy",
      });
    });

    it("does not dismiss anything when a session closes: the backend dismisses its member", async () => {
      await loadTeam(teamWithSessions({ builder: "s1" }));

      onTerminalChange(
        { sessions: [] } as never,
        { sessions: [session("s1")] } as never,
      );

      expect(api.dismissMember).not.toHaveBeenCalled();
      expect(requestCloseTerminal).not.toHaveBeenCalled();
    });

    it("clears the pick and the open terminal when the member leaves the team", async () => {
      await loadTeam(teamWithSessions({ builder: "s1" }));
      store().openTerminal("builder");
      store().select("builder");

      await loadTeam(
        snapshot({
          members: snapshot().members.filter((m) => m.id !== "builder"),
        }),
      );

      expect(store().openIds).toEqual([]);
      expect(store().selectedId).toBeNull();
    });
  });

  describe("reviving an agent whose session ended", () => {
    /** The reviewer, a Claude agent, is on its old session, which is not open: its terminal is closed. */
    const closedReviewer = () =>
      loadTeam(teamWithSessions({ reviewer: "old-1" }));

    it("starts a fresh agent as the member's session, and adds no member", async () => {
      await closedReviewer();
      vi.mocked(agentLine).mockResolvedValue("claude");
      terminal.create.mockResolvedValue(session("s2"));
      api.snapshot.mockResolvedValue(teamWithSessions({ reviewer: "s2" }));

      expect(await store().reviveMember("reviewer")).toBe(true);

      expect(agentLine).toHaveBeenCalledWith("claude");
      expect(terminal.create).toHaveBeenCalledWith(AUTH, "claude", "reviewer");
      expect(member("reviewer")).toMatchObject({ sessionId: "s2" });
      expect(api.addMember).not.toHaveBeenCalled();
    });

    it("keeps the old session and closes nothing when the start is refused", async () => {
      await closedReviewer();
      vi.mocked(agentLine).mockResolvedValue("claude");
      terminal.create.mockRejectedValue(
        refused("the session belongs to another member"),
      );

      expect(await store().reviveMember("reviewer")).toBe(false);

      expect(terminal.close).not.toHaveBeenCalled();
      expect(member("reviewer")).toMatchObject({ sessionId: "old-1" });
    });

    it("keeps the member and shows the reason when its terminal cannot start", async () => {
      await closedReviewer();
      terminal.create.mockRejectedValue(new Error("no shell"));

      expect(await store().reviveMember("reviewer")).toBe(false);

      expect(toast.error).toHaveBeenCalledWith(copy.terminal.createFailed, {
        description: "no shell",
      });
    });

    it("starts nothing for a member whose session is still open", async () => {
      terminal.sessions = [session("old-1")];
      await closedReviewer();

      expect(await store().reviveMember("reviewer")).toBe(false);

      expect(terminal.create).not.toHaveBeenCalled();
    });

    it("starts nothing on a second request while the first one runs", async () => {
      await closedReviewer();
      let finishStart: (started: TerminalInfo) => void = () => {};
      terminal.create.mockReturnValue(
        new Promise<TerminalInfo>((resolve) => {
          finishStart = resolve;
        }),
      );
      api.snapshot.mockResolvedValue(teamWithSessions({ reviewer: "s2" }));

      const first = store().reviveMember("reviewer");
      expect(await store().reviveMember("reviewer")).toBe(false);
      finishStart(session("s2"));
      expect(await first).toBe(true);

      expect(terminal.create).toHaveBeenCalledTimes(1);
    });
  });

  describe("revealing a session the team has not read yet", () => {
    it("shows its member's terminal once the next team read brings the member", async () => {
      await loadTeam();
      store().showSession("s9");
      expect(store().openIds).toEqual([]);

      await loadTeam(teamWithSessions({ builder: "s9" }));

      expect(store().openIds).toEqual(["builder"]);
      expect(store().selectedId).toBe("builder");
    });

    it("keeps the map in place for a newly launched session when its backend member arrives", async () => {
      await loadTeam();
      store().showSession("s9", { keepCamera: true });
      await loadTeam(teamWithSessions({ builder: "s9" }));

      expect(store().openIds).toEqual(["builder"]);
      expect(shouldFollowTerminalOpen("builder")).toBe(false);

      store().closeTerminal("builder");
      store().showSession("s9");
      expect(shouldFollowTerminalOpen("builder")).toBe(true);
    });
  });
});

describe("team open terminals", () => {
  it("keeps the open terminals in the order they were opened, and closes them one at a time", () => {
    useTeamStore.setState({ openIds: [] });
    const { openTerminal, closeTerminal } = useTeamStore.getState();

    openTerminal("builder");
    openTerminal("reviewer");
    openTerminal("builder");
    expect(useTeamStore.getState().openIds).toEqual(["reviewer", "builder"]);

    closeTerminal("reviewer");
    expect(useTeamStore.getState().openIds).toEqual(["builder"]);
  });
});

describe("picking a note or a member", () => {
  it("a note pick and a member pick replace each other, and clearing the pick clears both", () => {
    store().select("builder");
    store().selectNote({ worktree: "/work/auth", name: "Plan" });
    expect(store().selectedId).toBeNull();
    expect(store().selectedNote).toEqual({
      worktree: "/work/auth",
      name: "Plan",
    });

    store().select("reviewer");
    expect(store().selectedId).toBe("reviewer");
    expect(store().selectedNote).toBeNull();

    store().select(null);
    expect(store().selectedId).toBeNull();
    expect(store().selectedNote).toBeNull();
  });

  it("counts every pick, a repeated one included, and a clear does not count", () => {
    const before = store().pickSerial;
    store().select("builder");
    store().select("builder");
    store().selectNote({ worktree: "/work/auth", name: "Plan" });
    expect(store().pickSerial).toBe(before + 3);

    store().select("reviewer", { revealContext: false });
    expect(store().selectedId).toBe("reviewer");
    expect(store().pickSerial).toBe(before + 3);

    store().select(null);
    store().selectNote(null);
    expect(store().pickSerial).toBe(before + 3);
  });
});

describe("the side panel's member and the focused terminal", () => {
  it("shows a member's sheet only for a pick that reveals the context", () => {
    store().select("builder");
    expect(store().detailsId).toBe("builder");

    // Working in another terminal picks it, and the side panel keeps the sheet it had.
    store().select("reviewer", { revealContext: false });
    expect(store().selectedId).toBe("reviewer");
    expect(store().detailsId).toBe("builder");

    store().select(null);
    expect(store().detailsId).toBeNull();
  });

  it("going back to the overview keeps the pick and the focused terminal", async () => {
    await loadTeam(
      snapshot({
        members: snapshot().members.map((m) =>
          m.id === "builder" ? { ...m, sessionId: "s-builder" } : m,
        ),
      }),
    );
    store().select("builder");
    store().focusTerminal("builder");

    store().showDetails(null);
    expect(store().detailsId).toBeNull();
    expect(store().selectedId).toBe("builder");
    expect(store().focusedTerminalId).toBe("builder");
  });

  it("focuses a terminal by opening and picking it without changing the side panel", async () => {
    await loadTeam(
      snapshot({
        members: snapshot().members.map((m) =>
          m.id === "builder" ? { ...m, sessionId: "s-builder" } : m,
        ),
      }),
    );
    useTeamStore.setState({ openIds: [] });
    store().select("lead");

    store().focusTerminal("builder");
    expect(store()).toMatchObject({
      focusedTerminalId: "builder",
      selectedId: "builder",
      detailsId: "lead",
      openIds: ["builder"],
    });
    expect(terminal.requestFocus).toHaveBeenCalledWith("s-builder");

    store().focusTerminal(null);
    expect(store().focusedTerminalId).toBeNull();
    expect(store().openIds).toEqual(["builder"]);
  });

  it("does not focus a member without a session", async () => {
    await loadTeam();
    store().focusTerminal("lead");
    expect(store().focusedTerminalId).toBeNull();
  });
});

describe("notes in the workspace", () => {
  it("keeps the map preference separate for notes with the same name in different worktrees", () => {
    expect(isNoteOnMap(store().noteMapVisibility, AUTH, "Plan")).toBe(true);
    store().setNoteOnMap(AUTH, "Plan", false);
    expect(isNoteOnMap(store().noteMapVisibility, AUTH, "Plan")).toBe(false);
    expect(isNoteOnMap(store().noteMapVisibility, "/work/readme", "Plan")).toBe(
      true,
    );
    store().setNoteOnMap(AUTH, "Plan", true);
    expect(isNoteOnMap(store().noteMapVisibility, AUTH, "Plan")).toBe(true);
  });

  it("can choose a note in the open shelf without requesting a new canvas pick", () => {
    const before = store().pickSerial;
    const note = { worktree: AUTH, name: "Plan" };
    store().selectNote(note, { revealContext: false });
    expect(store().selectedNote).toEqual(note);
    expect(store().pickSerial).toBe(before);
    store().selectNote(note);
    expect(store().pickSerial).toBe(before + 1);
  });

  it("distinguishes sidebar creation from explicit creation on the map", () => {
    store().startNote({ pinToMap: true });
    expect(store().createNoteOnMap).toBe(true);
    store().stopNote();
    store().startNote();
    expect(store().createNoteOnMap).toBe(false);
  });
});
