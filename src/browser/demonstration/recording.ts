/** Where the person's recording of a tab stands: none, running, or stopped and waiting for review. */
export type RecordingStatus = "idle" | "recording" | "draft";

/** A skill name the bots' skill service accepts: lowercase letters, digits and hyphens, 64 at most. */
export const SKILL_NAME_PATTERN = /^[a-z0-9-]{1,64}$/;
/** The longest description a skill keeps, in characters. */
export const SKILL_DESCRIPTION_MAX_CHARS = 1024;
/** The largest script a skill keeps, in bytes. */
export const SKILL_BODY_MAX_BYTES = 64 * 1024;

/** What the person chose to keep as a skill. The bot it goes to is chosen apart from this. */
export interface SkillDraft {
  name: string;
  description: string;
  body: string;
}

/** The first thing wrong with a skill draft. */
export type SkillDraftProblem = "name" | "description" | "body";

export function canStartRecording(status: RecordingStatus): boolean {
  return status === "idle";
}

export function canStopRecording(status: RecordingStatus): boolean {
  return status === "recording";
}

/** A running recording and a stopped draft are both thrown away by discarding. */
export function canDiscard(status: RecordingStatus): boolean {
  return status !== "idle";
}

/** Saving needs a stopped draft that passes the checks, and a bot to keep the skill. */
export function canSave(
  status: RecordingStatus,
  draft: SkillDraft,
  bot: string | null,
): boolean {
  return (
    status === "draft" && bot !== null && skillDraftProblem(draft) === null
  );
}

/**
 * The first thing wrong with a skill draft, or null when it can be saved. The backend checks the
 * same things again, so this only spares the person a round trip.
 */
export function skillDraftProblem(draft: SkillDraft): SkillDraftProblem | null {
  if (!SKILL_NAME_PATTERN.test(draft.name)) return "name";
  const description = draft.description.trim();
  if (
    description === "" ||
    [...description].length > SKILL_DESCRIPTION_MAX_CHARS
  ) {
    return "description";
  }
  const bytes = new TextEncoder().encode(draft.body).length;
  if (draft.body.trim() === "" || bytes > SKILL_BODY_MAX_BYTES) return "body";
  return null;
}

/** Whether the person must pick the bot: a worktree tab's skill goes to a bot they choose. */
export function botChoiceNeeded(bot: string | null): boolean {
  return bot === null;
}

/** The bot a skill is saved to: the tab's own bot, or the one the person picked for a worktree tab. */
export function targetBot(
  bot: string | null,
  chosen: string | null,
): string | null {
  return bot ?? chosen;
}

/** What the agent may read of the tab: a note says it waits until the person shares the page. */
export function agentReadingNote(agentReadsPage: boolean): "reads" | "waits" {
  return agentReadsPage ? "reads" : "waits";
}
