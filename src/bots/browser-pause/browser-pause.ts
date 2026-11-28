/**
 * The pause of a bot's browser work, as the panel shows it. The stages mirror
 * `bots::bot_browser_pause::Stage` in the backend; nothing here reads or writes the page.
 */

export type PauseStage =
  | "paused"
  | "returned"
  | "resumed"
  | "discarded"
  | "tabClosed"
  | "restarted"
  | "controlLost";

/** What the panel shows of a pause: the stage, the host it began on, and how many actions the bot sent. */
export interface PauseView {
  stage: PauseStage;
  host: string;
  actionsSent: number;
  readSinceReturn: boolean;
}

/**
 * How the person may resume. Only the person's own press resumes; the bot never does. A resume on the same
 * tab needs the tab handed back and read again; a closed tab or a new engine run needs a new tab.
 */
export type ResumeChoice = "resume" | "readFirst" | "newTab" | "none";

export function resumeChoice(view: PauseView): ResumeChoice {
  switch (view.stage) {
    case "returned":
      return view.readSinceReturn ? "resume" : "readFirst";
    case "tabClosed":
    case "restarted":
      return "newTab";
    default:
      return "none";
  }
}

/** A pause ends when resumed or discarded; a discard is offered until then. */
export function canDiscard(view: PauseView): boolean {
  return view.stage !== "resumed" && view.stage !== "discarded";
}

/**
 * Whether the bot may have finished the external actions it sent before the pause. The panel says so,
 * because nothing is sent again and the bot checks the state instead.
 */
export function mayHaveHappened(view: PauseView): boolean {
  return view.actionsSent > 0 && view.stage !== "paused";
}

/** The actions the person may take on a paused bot tab. The bot takes none of them. */
export type PersonChoice = "resume" | "linkNewTab" | "discard";

/** The person's choices for this pause, in the order the panel shows them. */
export function personChoices(view: PauseView): PersonChoice[] {
  const choices: PersonChoice[] = [];
  const choice = resumeChoice(view);
  if (choice === "resume") choices.push("resume");
  if (choice === "newTab") choices.push("linkNewTab");
  if (canDiscard(view)) choices.push("discard");
  return choices;
}

/** The request the panel sends for a person's choice: the shape of the browser route's UI action. */
export type UiRequest =
  | { kind: "resume" }
  | { kind: "linkNewTab"; page: number }
  | { kind: "discard" };

/** The request for a choice the panel offers; the new tab is the one the person picked. */
export function requestFor(
  choice: PersonChoice,
  newTab: number | null,
): UiRequest | null {
  if (choice === "resume") return { kind: "resume" };
  if (choice === "discard") return { kind: "discard" };
  return newTab === null ? null : { kind: "linkNewTab", page: newTab };
}
