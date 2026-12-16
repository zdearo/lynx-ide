import { useMemo } from "react";
import { toast } from "sonner";
import { create } from "zustand";
import { useShallow } from "zustand/react/shallow";

import type {
  BotSummary,
  HarnessId,
  NewTeamMember,
  TeamMember as TeamMemberRecord,
  TeamNote,
  TeamSnapshot,
  TerminalInfo,
} from "@/bindings";
import { currentPresets } from "@/agents/agent-catalog-store";
import { type BotProvider } from "@/bots/bot-colors";
import { isMockBackend } from "@/dev/mock-mode";
import { errorMessage } from "@/lib/error-message";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import { markPerformanceActivity } from "@/settings/performance-probe";
import {
  TEAM_DOCS_MEMBERS,
  TEAM_MEMBERS,
  TEAM_NEEDS_YOU_ID,
  type TeamMember,
  type TeamMemberBase,
  type WorkerState,
} from "@/team/team-fixtures";
import { teamBackend, onTeamChanged } from "@/team/team-backend";
import { membersNow } from "@/team/member-session";
import { isDrawn } from "@/team/team-hierarchy";
import type { SiblingOrder } from "@/team/team-layout";
import type { CardSize } from "@/team/team-canvas-model";
import { activityOf } from "@/team/team-live";
import type { TeamPair } from "@/team/team-pairs";
import { clearTeamNoteDraft } from "@/team/team-note-drafts";
import type { NoteLink } from "@/team/team-note-links";
import { agentLine, requestCloseTerminal } from "@/terminal/terminal-actions";
import { useTerminalStore } from "@/terminal/terminal-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { copy } from "@/ui-copy";

/** A worktree's central area: its terminals, or the team. */

/** Omit over each variant of a union, so the fields of one kind are not lost. */
type DistributiveOmit<T, K extends PropertyKey> = T extends unknown
  ? Omit<T, K>
  : never;

/** What the add dialog sends. The store fills in the worktree on the sidebar and, for an agent, its terminal. */
// A task is never set when a member is added: the orchestrator gives it later, and a member without one only talks.
export type MemberDraft = DistributiveOmit<
  NewTeamMember,
  "worktree" | "sessionId" | "task" | "acceptance" | "dependsOn"
> & { configureFirst?: boolean };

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
  /** Whether the backend has sent the team once. The screen waits for it, so an empty team is not shown first. */
  loaded: boolean;
  /** Every worktree's members. The screen shows the ones in the worktree selected on the sidebar. */
  members: TeamMember[];
  pairs: TeamPair[];
  /** Every worktree's notes, as the backend keeps them. The screen shows the ones in the worktree selected on the sidebar. */
  notes: TeamNote[];
  /** The links between notes and members, in every worktree. A link changes no task, dependency or orchestrator. */
  noteLinks: NoteLink[];
  /** Whether the new note dialog is open. */
  creatingNote: boolean;
  createNoteOnMap: boolean;
  noteMapVisibility: Record<string, boolean>;
  /** The members whose own members are listed under them: each member's flag from the backend's snapshot. */
  expanded: string[];
  selectedId: string | null;
  /**
   * The member whose sheet the side panel shows. A pick that reveals the context sets it; working in a terminal selects
   * without it, so the side panel stays as it was.
   */
  detailsId: string | null;
  /** The member whose terminal fills the map. The map drops it when that terminal can no longer be shown. */
  focusedTerminalId: string | null;
  /** The note picked on the map, by worktree and name: the side panel shows its context instead of a member's. */
  selectedNote: { worktree: string; name: string } | null;
  /** Counts every pick on the map, a member already picked included: the side panel opens its sheet on each one. */
  pickSerial: number;
  /** How many rows each member sits below its default row, by id. */
  extraRows: Record<string, number>;
  /** The size of each card the user resized, by id. A card not listed has the default size. */
  cardSizes: Record<string, CardSize>;
  /** The left-to-right order of each member's own members, once the user has moved one sideways. */
  siblingOrder: SiblingOrder;
  /** Fits the drawn map on screen. Set while the map is on screen, null otherwise. */
  fitMap: (() => void) | null;
  /** Toggles the selected map’s terminal focus, returning whether it took the shortcut. */
  toggleTerminalFocus: (() => boolean) | null;
  /** The members whose terminal is open on the map, in the order they were opened. Kept per member, across reloads. */
  openIds: string[];
  /** Terminals still to open by a batch (open all, or the restore on load). The camera waits for them. */
  openingPending: number;
  /** The size of each open terminal the user resized, by id. A terminal not listed has the default size. */
  terminalSizes: Record<string, CardSize>;
  /** Whether the add-member dialog is open. */
  addOpen: boolean;
  editingAgentId: string | null;
  centerMember: ((id: string) => void) | null;
  goToBot: (id: string) => void;

  /** Reads the team from the backend. A read that a newer one overtakes is dropped. */
  load: () => Promise<void>;
  showSession: (sessionId: string, options?: { keepCamera?: boolean }) => void;
  openTerminal: (id: string, options?: { keepCamera?: boolean }) => void;
  closeTerminal: (id: string) => void;
  setTerminalSize: (id: string, size: CardSize) => void;
  select: (id: string | null, options?: { revealContext?: boolean }) => void;
  /** Shows a member's sheet in the side panel, or the overview with null. It changes neither the pick nor the focus. */
  showDetails: (id: string | null) => void;
  /** Focuses a member's open terminal, picking it without changing the side panel; null leaves the focus. */
  focusTerminal: (id: string | null) => void;
  revealMember: (id: string) => Promise<boolean>;
  /** Picks a note on the map. It replaces a member's pick, and a member's pick replaces it. */
  selectNote: (
    note: { worktree: string; name: string } | null,
    options?: { revealContext?: boolean },
  ) => void;
  /** Opens or closes a member's branch in the backend. Shows nothing until the team is read again. */
  toggle: (id: string) => Promise<void>;
  /** The changes below change the backend and show nothing until its event brings the team again. A refused one changes nothing. */
  dismiss: (id: string) => Promise<void>;
  setLinked: (from: string, to: string, linked: boolean) => Promise<void>;
  startNote: (options?: { pinToMap?: boolean }) => void;
  setNoteOnMap: (worktree: string, name: string, shown: boolean) => void;
  stopNote: () => void;
  /**
   * Creates the note when `expected` is null. An edit only saves if the note still reads `expected`.
   */
  saveNote: (
    worktree: string,
    name: string,
    expected: string | null,
    content: string,
    options?: { pinToMap?: boolean },
  ) => Promise<"saved" | "conflict" | "failed">;
  removeNote: (worktree: string, name: string) => Promise<void>;
  linkNote: (worktree: string, name: string, memberId: string) => Promise<void>;
  unlinkNote: (
    worktree: string,
    name: string,
    memberId: string,
  ) => Promise<void>;
  setOrchestrator: (id: string, on: boolean) => Promise<void>;
  /** Puts a member under an orchestrator, or under no one (null). */
  setParent: (id: string, parentId: string | null) => Promise<void>;
  setExtraRows: (id: string, rows: number) => void;
  setCardSize: (id: string, size: CardSize) => void;
  setSiblingOrder: (order: SiblingOrder) => void;
  setAddOpen: (open: boolean) => void;
  /** Adds a member to the worktree on the sidebar and picks it. False when it was refused, and the dialog keeps what was typed. */
  addMember: (input: MemberDraft) => Promise<boolean>;
  /**
   * Starts an agent member's session again in its worktree: its conversation when the list still has it, else a fresh
   * agent. The new session becomes the member's. False when it could not start or the team refused it.
   */
  reviveMember: (id: string) => Promise<boolean>;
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

/** Opens a member's branch in the backend when it is shut, so the members under it show. */
async function openBranch(id: string): Promise<boolean> {
  if (useTeamStore.getState().expanded.includes(id)) return true;
  return (await change(() => teamBackend.setExpanded(id, true))) !== null;
}

/** The mock's seeded members. They have no session and show the simulated output their fixtures carry. */
const SEEDED_IDS: ReadonlySet<string> = new Set(
  [...TEAM_MEMBERS, ...TEAM_DOCS_MEMBERS].map((member) => member.id),
);

/** Whether a member is one of the mock's seeded fixtures. */
export function isSeededMember(id: string): boolean {
  return SEEDED_IDS.has(id);
}

/**
 * Starts a fresh agent's terminal in a worktree, as the terminal menu starts it. Null when it could not start; the
 * reason is shown.
 */
async function startAgentSession(
  worktree: string,
  harness: HarnessId,
  memberId: string,
): Promise<TerminalInfo | null> {
  try {
    // A local installation's flags are not a launch policy for another machine.
    const command = isSshWorktreeKey(worktree)
      ? (currentPresets().find((preset) => preset.harness === harness)
          ?.command ?? null)
      : await agentLine(harness);
    if (command === null) throw new Error(`no terminal preset for ${harness}`);
    return await useTerminalStore
      .getState()
      .create(worktree, command, memberId);
  } catch (error) {
    toast.error(copy.terminal.createFailed, {
      description: errorMessage(error),
    });
    return null;
  }
}

/** The bot a bot member is, from the Bots list. Undefined while the list is not loaded, or the bot is gone. */
export function botOf(
  member: TeamMember,
  bots: readonly BotSummary[] | null,
): BotSummary | undefined {
  return member.kind === "bot"
    ? bots?.find((bot) => bot.id === member.botId)
    : undefined;
}

/** A member's second line on its card: the agent's name, or a bot's provider and model. */
export function engineOf(
  member: TeamMember,
  bots: readonly BotSummary[] | null,
): string {
  if (member.kind === "agent") {
    if (!member.harness) return member.sessionId ? "" : copy.team.noAgentYet;
    const label = agentNameOf(member.harness);
    return member.role === label ? "" : label;
  }
  const bot = botOf(member, bots);
  if (!bot) return "";
  const provider =
    copy.bots.providers[bot.provider as BotProvider] ?? bot.provider;
  return copy.team.engine(provider, bot.model);
}

// The open terminals are kept per member in this viewer's browser: a convenience, so the map comes back as it was.
const OPEN_KEY = "lynx.team.open";
const NOTE_MAP_KEY = "lynx.team.noteMapVisibility";

function noteMapKey(worktree: string, name: string): string {
  return JSON.stringify([worktree, name]);
}

/** Existing notes remain on their map until the user explicitly unpins them. */
export function isNoteOnMap(
  visibility: Record<string, boolean>,
  worktree: string,
  name: string,
): boolean {
  return visibility[noteMapKey(worktree, name)] ?? true;
}

function readNoteMapVisibility(): Record<string, boolean> {
  try {
    const parsed: unknown = JSON.parse(
      localStorage.getItem(NOTE_MAP_KEY) ?? "{}",
    );
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? Object.fromEntries(
          Object.entries(parsed).filter(
            (entry): entry is [string, boolean] =>
              typeof entry[1] === "boolean",
          ),
        )
      : {};
  } catch {
    return {};
  }
}

function storeNoteMapVisibility(visibility: Record<string, boolean>): void {
  try {
    localStorage.setItem(NOTE_MAP_KEY, JSON.stringify(visibility));
  } catch {
    // The map can still use the preference for this run if storage is unavailable.
  }
}

function readOpenIds(): string[] {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(OPEN_KEY) ?? "[]");
    return Array.isArray(parsed)
      ? parsed.filter((id) => typeof id === "string")
      : [];
  } catch {
    return [];
  }
}

function saveOpenIds(openIds: readonly string[]) {
  try {
    localStorage.setItem(OPEN_KEY, JSON.stringify(openIds));
  } catch {
    // Not remembering is fine.
  }
}

/** Opens a member's terminal, or a bot's chat, on its card; the member is picked too, as the card's double click does. */
export function openMember(id: string) {
  const store = useTeamStore.getState();
  store.select(id);
  store.openTerminal(id);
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

/** The team on screen: the members of the worktree selected on the sidebar. */
export function useTeamMembers(): TeamMember[] {
  const worktree = useWorkspaceStore((state) => state.selectedWorktreePath);
  return useTeamMembersOf(worktree);
}

/** A member's role by id, or undefined once it is gone from the team. */
export function roleOf(
  members: readonly TeamMember[],
  id: string | null,
): string | undefined {
  return members.find((member) => member.id === id)?.role;
}

/** The agent's name as the presets give it, e.g. "Claude Code". */
export function agentNameOf(harness: HarnessId): string {
  return (
    currentPresets().find((preset) => preset.harness === harness)?.label ??
    harness
  );
}

/**
 * The team the backend has sent. The top orchestrator of each tree opens the first time it is seen, so its members
 * show. After that the user's choice is stored, and a reload keeps it.
 */
function teamOf(
  snapshot: TeamSnapshot,
  selectedId: string | null,
  detailsId: string | null,
  previous: TeamMember[],
): Partial<TeamState> {
  const has = (id: string | null) =>
    snapshot.members.some((member) => member.id === id);
  return {
    expanded: snapshot.members
      .filter((member) => member.expanded)
      .map((member) => member.id),
    loaded: true,
    members: keepUnchanged(snapshot.members.map(memberOf), previous),
    pairs: snapshot.pairs.map(({ a, b }) => ({ from: a, to: b })),
    notes: snapshot.notes,
    noteLinks: snapshot.noteLinks,
    // A picked member that the team no longer has is not picked.
    selectedId: has(selectedId) ? selectedId : null,
    detailsId: has(detailsId) ? detailsId : null,
  };
}

/** The newest read of the team. Only it may write, so a slow earlier read cannot overwrite it. */
let latestLoad = 0;

/** Members whose agent is being started again. A second request for one of them does nothing. */
const revivingIds = new Set<string>();

/** How many terminals open per frame while restoring the last session: each one mounts a terminal, and a frame holds one. */
const OPEN_PER_FRAME = 1;

// The terminals still to restore, and the frame that opens the next batch.
let opening: string[] = [];
let openingFrame: number | null = null;
// The terminals open when the app last closed: they reopen a few per frame once the team is on screen.
let restoring: string[] = readOpenIds();

function cancelOpening() {
  if (openingFrame !== null) cancelAnimationFrame(openingFrame);
  openingFrame = null;
  opening = [];
  useTeamStore.setState({ openingPending: 0 });
}

function openNextBatch() {
  openingFrame = null;
  const batch = opening.splice(0, OPEN_PER_FRAME);
  useTeamStore.setState((state) => {
    const fresh = batch.filter(
      (id) =>
        !state.openIds.includes(id) &&
        state.members.some((member) => member.id === id),
    );
    return {
      openingPending: opening.length,
      ...(fresh.length > 0 ? { openIds: [...state.openIds, ...fresh] } : {}),
    };
  });
  if (opening.length > 0) openingFrame = requestAnimationFrame(openNextBatch);
}

/** Reopens the terminals of the last session, a few per frame, once the team is on the screen. */
export function restoreOpenTerminals() {
  if (restoring.length === 0) return;
  cancelOpening();
  opening = restoring;
  restoring = [];
  useTeamStore.setState({ openingPending: opening.length });
  openingFrame = requestAnimationFrame(openNextBatch);
}

/** The session a reveal waits for: its member is not in the team yet, so the next team read shows it. */
let sessionToShow: { id: string; keepCamera: boolean } | null = null;
const cameraHeldOnOpen = new Set<string>();

/** A newly launched terminal adds a card without moving an already visible map. */
export function shouldFollowTerminalOpen(id: string): boolean {
  return !cameraHeldOnOpen.has(id);
}

/** The team on screen. Its members and lines come from the backend; the rest is the screen's own state. */
export const useTeamStore = create<TeamState>((set, get) => ({
  loaded: false,
  members: [],
  pairs: [],
  notes: [],
  expanded: [],
  // The mock opens on its seeded pick; the real app starts with nothing picked.
  selectedId: isMockBackend() ? TEAM_NEEDS_YOU_ID : null,
  detailsId: isMockBackend() ? TEAM_NEEDS_YOU_ID : null,
  focusedTerminalId: null,
  selectedNote: null,
  pickSerial: 0,
  extraRows: {},
  cardSizes: {},
  siblingOrder: {},
  fitMap: null,
  toggleTerminalFocus: null,
  openIds: [],
  openingPending: 0,
  terminalSizes: {},
  noteLinks: [],
  creatingNote: false,
  createNoteOnMap: false,
  noteMapVisibility: readNoteMapVisibility(),
  addOpen: false,
  editingAgentId: null,
  centerMember: null,

  load: async () => {
    const sequence = ++latestLoad;
    try {
      const snapshot = await teamBackend.snapshot();
      if (sequence !== latestLoad) return;
      set((state) =>
        teamOf(snapshot, state.selectedId, state.detailsId, state.members),
      );
      // A terminal open on a member who left the team has nothing to show.
      const { openIds, members } = get();
      const kept = openIds.filter((id) =>
        members.some((member) => member.id === id),
      );
      if (kept.length !== openIds.length) {
        for (const id of openIds) {
          if (!kept.includes(id)) cameraHeldOnOpen.delete(id);
        }
        set({ openIds: kept });
      }
      if (
        sessionToShow &&
        members.some(
          (member) =>
            member.kind === "agent" && member.sessionId === sessionToShow?.id,
        )
      ) {
        get().showSession(sessionToShow.id, sessionToShow);
      }
    } catch (error) {
      toast.error(copy.team.loadFailed, { description: errorMessage(error) });
    }
  },
  showSession: (sessionId, { keepCamera = false } = {}) => {
    const member = get().members.find(
      (entry) => entry.kind === "agent" && entry.sessionId === sessionId,
    );
    sessionToShow = member ? null : { id: sessionId, keepCamera };
    if (member) {
      get().openTerminal(member.id, { keepCamera });
      get().select(member.id);
    }
  },
  openTerminal: (id, { keepCamera = false } = {}) => {
    if (keepCamera) cameraHeldOnOpen.add(id);
    else cameraHeldOnOpen.delete(id);
    set((state) => {
      if (!state.openIds.includes(id))
        markPerformanceActivity("teamNodeExpand");
      return { openIds: [...state.openIds.filter((open) => open !== id), id] };
    });
  },
  closeTerminal: (id) => {
    cameraHeldOnOpen.delete(id);
    opening = opening.filter((pending) => pending !== id);
    set((state) => ({
      openIds: state.openIds.filter((open) => open !== id),
    }));
  },
  setTerminalSize: (id, size) =>
    set((state) => ({
      terminalSizes: { ...state.terminalSizes, [id]: size },
    })),
  select: (selectedId, { revealContext = true } = {}) => {
    set((state) => ({
      selectedId,
      detailsId:
        selectedId === null || revealContext ? selectedId : state.detailsId,
      selectedNote: null,
      pickSerial:
        selectedId !== null && revealContext
          ? state.pickSerial + 1
          : state.pickSerial,
    }));
    // The picked agent's terminal is the worktree's active one, so keys typed for the worktree reach what is on screen.
    const picked = get().members.find((member) => member.id === selectedId);
    if (picked?.kind === "agent" && picked.sessionId)
      useTerminalStore.getState().setActive(picked.worktree, picked.sessionId);
  },
  showDetails: (detailsId) => set({ detailsId }),
  focusTerminal: (id) => {
    if (id === null) {
      set({ focusedTerminalId: null });
      return;
    }
    const member = get().members.find((candidate) => candidate.id === id);
    if (member?.kind !== "agent" || !member.sessionId) return;
    get().select(id, { revealContext: false });
    if (!get().openIds.includes(id)) get().openTerminal(id);
    set({ focusedTerminalId: id });
    useTerminalStore.getState().requestFocus(member.sessionId);
  },
  selectNote: (selectedNote, { revealContext = true } = {}) =>
    set((state) => ({
      selectedNote,
      selectedId: null,
      detailsId: null,
      pickSerial:
        selectedNote && revealContext ? state.pickSerial + 1 : state.pickSerial,
    })),
  revealMember: async (id) => {
    const { members, expanded } = get();
    const byId = new Map(members.map((member) => [member.id, member]));
    const member = byId.get(id);
    if (!member) return false;
    const closed = [];
    const seen = new Set([id]);
    for (let parent = member.parentId; parent !== null;) {
      const ancestor = byId.get(parent);
      if (!ancestor || seen.has(parent)) return false;
      seen.add(parent);
      if (!expanded.includes(parent)) closed.push(parent);
      parent = ancestor.parentId;
    }
    for (const parent of closed.reverse()) {
      if (!(await openBranch(parent))) return false;
    }
    if (closed.length) await get().load();
    return isDrawn(get().members, get().expanded, id);
  },
  toggle: async (id) => {
    const open = get().expanded.includes(id);
    const done = await change(() => teamBackend.setExpanded(id, !open));
    // A collapse that hides the picked member clears the pick, as a dismiss does. The next team read shows the rest.
    if (done && open) {
      const { selectedId, members, expanded } = get();
      if (
        selectedId !== null &&
        !isDrawn(
          members,
          expanded.filter((other) => other !== id),
          selectedId,
        )
      ) {
        set({ selectedId: null });
      }
    }
  },
  setOrchestrator: async (id, on) => {
    await change(() => teamBackend.setOrchestrator(id, on));
  },
  setParent: async (id, parentId) => {
    if (!(await change(() => teamBackend.setParent(id, parentId)))) return;
    // This member goes last on its new orchestrator's row, at its default level.
    set((state) => ({
      extraRows: { ...state.extraRows, [id]: 0 },
      siblingOrder: Object.fromEntries(
        Object.entries(state.siblingOrder).map(([key, ids]) => [
          key,
          ids.filter((other) => other !== id),
        ]),
      ),
    }));
    if (parentId) await openBranch(parentId);
  },
  dismiss: async (id) => {
    // A running session asks first, and closing it dismisses its member, as the person's close does.
    const member = get().members.find((candidate) => candidate.id === id);
    const sessionId = member?.kind === "agent" ? member.sessionId : null;
    if (
      sessionId &&
      useTerminalStore.getState().sessions.some((s) => s.id === sessionId)
    ) {
      requestCloseTerminal(sessionId);
      return;
    }
    // The backend closes the member's session with it.
    const done = await change(() => teamBackend.dismissMember(id));
    if (!done) return;
    set((state) => ({
      selectedId: state.selectedId === id ? null : state.selectedId,
      detailsId: state.detailsId === id ? null : state.detailsId,
    }));
  },
  setLinked: async (from, to, linked) => {
    await change(() => teamBackend.setLinked(from, to, linked));
  },
  setExtraRows: (id, rows) =>
    set((state) => ({
      extraRows: { ...state.extraRows, [id]: Math.max(0, rows) },
    })),
  setCardSize: (id, size) =>
    set((state) => ({ cardSizes: { ...state.cardSizes, [id]: size } })),
  setSiblingOrder: (siblingOrder) => set({ siblingOrder }),
  startNote: ({ pinToMap = false } = {}) =>
    set({ creatingNote: true, createNoteOnMap: pinToMap }),
  setNoteOnMap: (worktree, name, shown) => {
    const visibility = {
      ...get().noteMapVisibility,
      [noteMapKey(worktree, name)]: shown,
    };
    set({ noteMapVisibility: visibility });
    storeNoteMapVisibility(visibility);
  },
  stopNote: () => set({ creatingNote: false }),
  saveNote: async (worktree, name, expected, content, { pinToMap } = {}) => {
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
      if (pinToMap !== undefined) get().setNoteOnMap(worktree, name, pinToMap);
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
    const visibility = { ...get().noteMapVisibility };
    delete visibility[noteMapKey(worktree, name)];
    set({ noteMapVisibility: visibility });
    storeNoteMapVisibility(visibility);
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
  setAddOpen: (addOpen) => set({ addOpen }),
  goToBot: (id) => {
    const worktree = useWorkspaceStore.getState().selectedWorktreePath;
    if (
      !get().members.some(
        (member) =>
          member.kind === "bot" &&
          member.id === id &&
          member.worktree === worktree,
      )
    )
      return;
    set({ addOpen: false });
    openMember(id);
    get().centerMember?.(id);
  },
  addMember: async (draft) => {
    const worktree = useWorkspaceStore.getState().selectedWorktreePath;
    if (!worktree) {
      toast.error(copy.team.add.noWorktree);
      return false;
    }
    // Picks the new member, and opens its parent so the member shows.
    const showAdded = async (
      added: TeamMemberRecord,
      parentId: string | null,
    ) => {
      if (useWorkspaceStore.getState().selectedWorktreePath !== worktree)
        return true;
      set({ selectedId: added.id, addOpen: false });
      if (draft.kind === "bot") openMember(added.id);
      if (parentId) await openBranch(parentId);
      return true;
    };

    if (draft.kind === "bot") {
      // A bot runs no session: it joins this worktree's team.
      const done = await change(() =>
        teamBackend.addMember({ ...draft, worktree }),
      );
      return done ? showAdded(done.value, null) : false;
    }

    // The member comes first; its agent then starts in this worktree as the member's session.
    const harness = draft.harness;
    if (!harness) return false;
    const done = await change(() =>
      teamBackend.addMember({
        ...draft,
        harness,
        dependsOn: [],
        task: "",
        acceptance: "",
        worktree,
        sessionId: null,
      }),
    );
    if (!done) return false;
    if (draft.configureFirst) {
      await showAdded(done.value, draft.parentId);
      if (useWorkspaceStore.getState().selectedWorktreePath === worktree)
        set({ editingAgentId: done.value.id });
      return true;
    }
    const session = await startAgentSession(worktree, harness, done.value.id);
    if (!session) {
      // The agent did not start, so its member leaves the team again.
      await change(() => teamBackend.dismissMember(done.value.id));
      return false;
    }
    return showAdded(done.value, draft.parentId);
  },
  reviveMember: async (id) => {
    const member = get().members.find((candidate) => candidate.id === id);
    if (member?.kind !== "agent" || !member.harness || revivingIds.has(id)) {
      return false;
    }
    // A session still open is not started again: the member would have two terminals.
    if (
      useTerminalStore
        .getState()
        .sessions.some((session) => session.id === member.sessionId)
    ) {
      return false;
    }
    // Set before the first await, so a second click while this one runs starts nothing.
    revivingIds.add(id);
    try {
      // The session starts as the member's, which replaces the old one.
      const session = await startAgentSession(
        member.worktree,
        member.harness,
        id,
      );
      if (!session) return false;
      await get().load();
      return true;
    } finally {
      revivingIds.delete(id);
    }
  },
}));

// The pick and an open terminal belong to the team on screen: a worktree switch leaves neither behind.
useWorkspaceStore.subscribe((state, previous) => {
  if (state.selectedWorktreePath !== previous.selectedWorktreePath) {
    useTeamStore.setState({
      selectedId: null,
      detailsId: null,
      focusedTerminalId: null,
      addOpen: false,
      editingAgentId: null,
      creatingNote: false,
    });
  }
});

/** Reads the team now and again each time the backend changes it. Returns the function that stops listening. */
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

// The open terminals are kept as they change, so a reload brings them back.
// Saved once the terminals are all open: a partial list written in between would lose the ones still to come.
useTeamStore.subscribe((state, previous) => {
  if (
    state.openIds !== previous.openIds &&
    restoring.length === 0 &&
    opening.length === 0
  ) {
    saveOpenIds(state.openIds);
  }
});
