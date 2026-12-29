import { useMemo } from "react";
import { toast } from "sonner";
import { create } from "zustand";
import { useShallow } from "zustand/react/shallow";

import type {
  HarnessId,
  TeamMember as TeamMemberRecord,
  TeamNote,
  TerminalInfo,
} from "@/bindings";
import { currentPresets } from "@/agents/agent-catalog-store";
import { isMockBackend } from "@/dev/mock-mode";
import { errorMessage } from "@/lib/error-message";
import {
  TEAM_DOCS_MEMBERS,
  TEAM_MEMBERS,
  type TeamMember,
  type TeamMemberBase,
  type WorkerState,
} from "@/team/team-fixtures";
import { teamBackend, onTeamChanged } from "@/team/team-backend";
import { membersNow } from "@/team/member-session";
import { activityOf } from "@/team/team-live";
import { clearTeamNoteDraft } from "@/team/team-note-drafts";
import type { NoteLink } from "@/team/team-note-links";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";

/** The simulated live fields of a member. The backend does not keep them yet. */
type TeamLive = Pick<
  TeamMemberBase,
  | "status"
  | "activity"
  | "branch"
  | "added"
  | "removed"
  | "waitingOn"
  | "note"
  | "question"
  | "output"
>;

const IDLE: TeamLive = {
  status: "idle",
  activity: { text: "", at: 0 },
  branch: null,
  added: 0,
  removed: 0,
  waitingOn: null,
  note: null,
  question: null,
  output: [],
};

/** The live fields by member id. Only the mock has them, seeded from its fixtures; the real app starts every member idle. */
const LIVE: Record<string, TeamLive> = isMockBackend()
  ? Object.fromEntries(
      [...TEAM_MEMBERS, ...TEAM_DOCS_MEMBERS].map((member) => [
        member.id,
        {
          status: member.status,
          activity: member.activity,
          branch: member.branch,
          added: member.added,
          removed: member.removed,
          waitingOn: member.waitingOn,
          note: member.note,
          question: member.question,
          output: member.output,
        },
      ]),
    )
  : {};

interface TeamState {
  /** Whether the backend has sent the team once. */
  loaded: boolean;
  /** Every worktree's members, the workers included. */
  members: TeamMember[];
  /** Every worktree's notes, as the backend keeps them. */
  notes: TeamNote[];
  /** The links between notes and members. */
  noteLinks: NoteLink[];
  /** Whether the new note dialog is open. */
  creatingNote: boolean;
  /** The note open in the Notes tab, by worktree and name. */
  selectedNote: { worktree: string; name: string } | null;

  /** Reads the team from the backend. A read that a newer one overtakes is dropped. */
  load: () => Promise<void>;
  selectNote: (note: { worktree: string; name: string } | null) => void;
  startNote: () => void;
  stopNote: () => void;
  /** Creates the note when `expected` is null. An edit only saves if the note still reads `expected`. */
  saveNote: (
    worktree: string,
    name: string,
    expected: string | null,
    content: string,
  ) => Promise<"saved" | "conflict" | "failed">;
  removeNote: (worktree: string, name: string) => Promise<void>;
  linkNote: (worktree: string, name: string, memberId: string) => Promise<void>;
  unlinkNote: (
    worktree: string,
    name: string,
    memberId: string,
  ) => Promise<void>;
}

/** A member the backend lists, with its live fields. One that lacks the agent or bot its kind names is refused, not guessed. */
function memberOf(record: TeamMemberRecord): TeamMember {
  const live = LIVE[record.id] ?? IDLE;
  const base = {
    id: record.id,
    worktree: record.worktree,
    role: record.role,
    parentId: record.parentId,
    orchestrator: record.orchestrator,
    task: record.task,
    acceptance: record.acceptance,
    taskState: record.taskState,
    dependsOn: record.dependsOn,
    executionWorktree: record.executionWorktree,
    lastMessage: record.lastMessage,
    workerState: workerStateOf(record.workerState),
    ...live,
    // The newest message is what the member last did. The mock's simulated activity stays for a member with none.
    activity: activityOf(record.lastMessage) ?? live.activity,
  };
  if (record.kind === "bot" && record.botId) {
    return { ...base, kind: "bot", botId: record.botId };
  }
  // An agent the orchestrator added has no harness until its first worker starts.
  if (record.kind === "agent") {
    return {
      ...base,
      kind: "agent",
      harness: record.harness,
      sessionId: record.sessionId,
    };
  }
  throw new Error(`team member ${record.id} is missing its bot`);
}

/** The worker state the backend sent, or null for a member that is no worker or a state Lynx does not know. */
function workerStateOf(value: string | null): WorkerState | null {
  return value === "running" ||
    value === "done" ||
    value === "failed" ||
    value === "stopped"
    ? value
    : null;
}

/** Each member's object from the last read when its content is the same, and the last list itself when nothing changed. */
function keepUnchanged(
  members: TeamMember[],
  previous: TeamMember[],
): TeamMember[] {
  const before = new Map(previous.map((member) => [member.id, member]));
  const kept = members.map((member) => {
    const old = before.get(member.id);
    return old && JSON.stringify(old) === JSON.stringify(member) ? old : member;
  });
  const unchanged =
    kept.length === previous.length &&
    kept.every((member, index) => member === previous[index]);
  return unchanged ? previous : kept;
}

/** Runs a backend change. Its value, or null when the backend refused it: then the message is shown and nothing changes. */
async function change<T>(run: () => Promise<T>): Promise<{ value: T } | null> {
  try {
    return { value: await run() };
  } catch (error) {
    toast.error(copy.team.changeRefused, { description: errorMessage(error) });
    return null;
  }
}

/** The members of one worktree's team. None when no worktree is given. */
export function membersOfWorktree(
  members: readonly TeamMember[],
  worktree: string | null,
): TeamMember[] {
  return worktree === null
    ? []
    : members.filter((member) => member.worktree === worktree);
}

/** The members of one worktree's team. The same array while that team does not change, so its canvas keeps its layout. */
export function useTeamMembersOf(worktree: string | null): TeamMember[] {
  const members = useTeamStore(
    useShallow((state) => membersOfWorktree(state.members, worktree)),
  );
  const sessions = useTerminalStore((state) => state.sessions);
  return useMemo(() => membersNow(members, sessions), [members, sessions]);
}

/** The agent's name as the presets give it, e.g. "Claude Code". */
export function agentNameOf(harness: HarnessId): string {
  return (
    currentPresets().find((preset) => preset.harness === harness)?.label ??
    harness
  );
}

/** The newest read of the team. Only it may write, so a slow earlier read cannot overwrite it. */
let latestLoad = 0;

/** The team as the backend keeps it: who the workers are, and the notes of each worktree. */
export const useTeamStore = create<TeamState>((set, get) => ({
  loaded: false,
  members: [],
  notes: [],
  noteLinks: [],
  creatingNote: false,
  selectedNote: null,

  load: async () => {
    const sequence = ++latestLoad;
    try {
      const snapshot = await teamBackend.snapshot();
      if (sequence !== latestLoad) return;
      set((state) => ({
        loaded: true,
        members: keepUnchanged(snapshot.members.map(memberOf), state.members),
        notes: snapshot.notes,
        noteLinks: snapshot.noteLinks,
      }));
    } catch (error) {
      toast.error(copy.team.loadFailed, { description: errorMessage(error) });
    }
  },
  selectNote: (selectedNote) => set({ selectedNote }),
  startNote: () => set({ creatingNote: true }),
  stopNote: () => set({ creatingNote: false }),
  saveNote: async (worktree, name, expected, content) => {
    const result = await change(() =>
      teamBackend.saveNote(worktree, name, expected, content),
    );
    if (result === null) return "failed";
    if (!result.value) {
      // The text on the screen is kept; the current one comes with the reload below.
      toast.warning(
        expected === null ? copy.team.note.exists : copy.team.note.moved,
      );
      await get().load();
      return "conflict";
    }
    if (expected === null) {
      set({ creatingNote: false });
      toast.success(copy.team.note.created(name));
    }
    await get().load();
    return "saved";
  },
  removeNote: async (worktree, name) => {
    const done = await change(() => teamBackend.deleteNote(worktree, name));
    if (done === null) return;
    clearTeamNoteDraft({ worktree, name });
    toast.success(copy.team.note.removed(name));
    await get().load();
  },
  linkNote: async (worktree, name, memberId) => {
    await change(() => teamBackend.linkNote(worktree, name, memberId));
    await get().load();
  },
  unlinkNote: async (worktree, name, memberId) => {
    await change(() => teamBackend.unlinkNote(worktree, name, memberId));
    await get().load();
  },
}));

export function watchTeam(): () => void {
  void useTeamStore.getState().load();
  return onTeamChanged(() => void useTeamStore.getState().load());
}

// A worker's card keeps the state the backend gave it: when a worker's process starts or ends, read the team again.
useTerminalStore.subscribe((state, previous) => {
  if (state.sessions === previous.sessions) return;
  const running = (sessions: readonly TerminalInfo[], id: string) =>
    sessions.find((session) => session.id === id)?.running ?? false;
  const workerChanged = useTeamStore
    .getState()
    .members.some(
      (member) =>
        member.kind === "agent" &&
        member.workerState !== null &&
        member.sessionId !== null &&
        running(state.sessions, member.sessionId) !==
          running(previous.sessions, member.sessionId),
    );
  if (workerChanged) void useTeamStore.getState().load();
});
