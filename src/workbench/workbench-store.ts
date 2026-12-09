import { create } from "zustand";
import {
  missionChanged,
  nextMissionState,
  normalizeMission,
  type Mission,
  type MissionInput,
} from "@/workbench/workbench-domain";

export type BotDraft = {
  name: string;
  instructions: string;
  provider: "claude" | "chatgpt";
};
const blankBot: BotDraft = { name: "", instructions: "", provider: "claude" };
export type Section = "inbox" | "missions" | "review" | "bots";
const STORAGE = "lynx.workbench.v1";
const MAX_MISSIONS = 50;
const MAX_DISMISSALS = 300;

const NEW_DRAFT = "new";
const draftKey = (id: string | null) => id ?? NEW_DRAFT;

function isMissionInput<T extends Partial<MissionInput>>(
  value: T | null,
): value is T & MissionInput {
  return Boolean(
    value &&
    typeof value.title === "string" &&
    typeof value.objective === "string" &&
    typeof value.boundary === "string" &&
    typeof value.worktree === "string" &&
    Array.isArray(value.checks) &&
    value.checks.every((check) => typeof check === "string"),
  );
}

function loadLocal() {
  try {
    const data = JSON.parse(localStorage.getItem(STORAGE) ?? "{}");
    const missions: Mission[] = Array.isArray(data.missions)
      ? data.missions
          .filter(
            (mission: Partial<Mission> | null) =>
              mission &&
              typeof mission.id === "string" &&
              isMissionInput(mission) &&
              Array.isArray(mission.checked) &&
              mission.checked.every(Number.isInteger) &&
              ["draft", "active", "complete"].includes(mission.state ?? "") &&
              (!mission.publication ||
                (typeof mission.publication.name === "string" &&
                  typeof mission.publication.body === "string")),
          )
          .slice(0, MAX_MISSIONS)
      : [];
    const edits: Record<string, MissionInput> = {};
    for (const key of [
      NEW_DRAFT,
      ...missions.filter(({ state }) => state === "draft").map(({ id }) => id),
    ]) {
      const value = data.edits?.[key];
      if (isMissionInput(value)) edits[key] = value;
    }
    const lastEdit =
      typeof data.lastEdit === "string" && Object.hasOwn(edits, data.lastEdit)
        ? (data.lastEdit as string)
        : null;
    const dismissed: string[] = Array.isArray(data.dismissed)
      ? data.dismissed
          .filter((id: unknown) => typeof id === "string")
          .slice(-MAX_DISMISSALS)
      : [];
    const draft: BotDraft =
      data.bot &&
      typeof data.bot.name === "string" &&
      typeof data.bot.instructions === "string" &&
      ["claude", "chatgpt"].includes(data.bot.provider)
        ? data.bot
        : blankBot;
    return { missions, dismissed, bot: draft, edits, lastEdit };
  } catch {
    return {
      missions: [],
      dismissed: [],
      bot: blankBot,
      edits: {} as Record<string, MissionInput>,
      lastEdit: null,
    };
  }
}

type LocalState = ReturnType<typeof loadLocal>;
interface WorkbenchStore extends LocalState {
  open: boolean;
  section: Section;
  reviewPath: string | null;
  diskError: boolean;
  show: () => void;
  hide: () => void;
  navigate: (section: Section, reviewPath?: string) => void;
  setDismissed: (id: string, dismissed: boolean) => void;
  editMission: (id: string | null, input: MissionInput) => void;
  saveMission: (id: string | null, mission: MissionInput) => string | null;
  transitionMission: (id: string, state: "active" | "complete") => void;
  setCheck: (id: string, index: number, checked: boolean) => void;
  markPublished: (
    id: string,
    publication: NonNullable<Mission["publication"]>,
  ) => void;
  removeDraft: (id: string) => void;
  saveBot: (bot: BotDraft) => void;
  clearBot: () => void;
}

const initial = loadLocal();
export const useWorkbenchStore = create<WorkbenchStore>((set, get) => {
  function persist(partial: Partial<LocalState>) {
    set(partial);
    const { missions, dismissed, bot, edits, lastEdit } = get();
    try {
      localStorage.setItem(
        STORAGE,
        JSON.stringify({ missions, dismissed, bot, edits, lastEdit }),
      );
      set({ diskError: false });
    } catch {
      set({ diskError: true });
    }
  }

  function dropEdit(id: string | null) {
    const key = draftKey(id);
    const { edits, lastEdit } = get();
    const next = { ...edits };
    delete next[key];
    return { edits: next, lastEdit: lastEdit === key ? null : lastEdit };
  }

  function patchMission(
    id: string,
    transform: (mission: Mission) => Mission | null,
  ) {
    const missions = get().missions;
    const existing = missions.find((mission) => mission.id === id);
    if (!existing) return;
    const changed = transform(existing);
    if (!changed) return;
    persist({
      missions: missions.map((mission) =>
        mission.id === id ? { ...changed, updated: Date.now() } : mission,
      ),
    });
  }

  return {
    ...initial,
    open:
      import.meta.env.DEV &&
      typeof window !== "undefined" &&
      new URLSearchParams(window.location.search).get("next") === "1",
    section: "inbox",
    reviewPath: null,
    diskError: false,
    show: () => set({ open: true }),
    hide: () => set({ open: false }),
    navigate: (section, reviewPath) =>
      set({ section, ...(reviewPath ? { reviewPath } : {}) }),
    setDismissed: (id, dismissed) => {
      const others = get().dismissed.filter((item) => item !== id);
      persist({
        dismissed: (dismissed ? [...others, id] : others).slice(
          -MAX_DISMISSALS,
        ),
      });
    },
    editMission: (id, input) => {
      const key = draftKey(id);
      const { missions, edits } = get();
      if (
        id &&
        !missions.some(
          (mission) => mission.id === id && mission.state === "draft",
        )
      )
        return;
      persist({ edits: { ...edits, [key]: input }, lastEdit: key });
    },
    saveMission: (id, input) => {
      const normalized = normalizeMission(input);
      if (id) {
        if (
          !get().missions.some(
            (mission) => mission.id === id && mission.state === "draft",
          )
        )
          return null;
        patchMission(id, (mission) => {
          if (mission.state !== "draft") return null;
          const changed = missionChanged(mission, normalized);
          if (!changed) return null;
          // An exported note belongs to one team. A scope change never writes back to it.
          return {
            ...mission,
            ...normalized,
            publication:
              mission.worktree === normalized.worktree
                ? mission.publication
                : undefined,
            checked: [],
          };
        });
        persist(dropEdit(id));
        return id;
      }
      const missions = get().missions;
      if (missions.length >= MAX_MISSIONS) return null;
      const newId = crypto.randomUUID();
      persist({
        ...dropEdit(null),
        missions: [
          {
            ...normalized,
            id: newId,
            state: "draft",
            checked: [],
            updated: Date.now(),
          },
          ...missions,
        ],
      });
      return newId;
    },
    transitionMission: (id, state) =>
      patchMission(id, (mission) => nextMissionState(mission, state)),
    setCheck: (id, index, checked) =>
      patchMission(id, (mission) => {
        if (
          mission.state !== "active" ||
          index < 0 ||
          index >= mission.checks.length
        )
          return null;
        const next = mission.checked.filter((position) => position !== index);
        if (checked) next.push(index);
        return { ...mission, checked: next };
      }),
    markPublished: (id, publication) =>
      patchMission(id, (mission) => ({ ...mission, publication })),
    removeDraft: (id) => {
      persist({
        ...dropEdit(id),
        missions: get().missions.filter(
          (mission) => mission.id !== id || mission.state !== "draft",
        ),
      });
    },
    saveBot: (bot) => persist({ bot }),
    clearBot: () => persist({ bot: blankBot }),
  };
});
