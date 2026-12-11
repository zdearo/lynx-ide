import { useCallback, useEffect, useState } from "react";

import { commands, type RecordingState } from "@/bindings";
import { RecordingPanel } from "@/browser/demonstration/RecordingPanel";
import {
  botChoiceNeeded,
  type SkillDraft,
} from "@/browser/demonstration/recording";
import { useBotsStore } from "@/bots/bots-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/** How often the state is read while the tab is shown: the agent's reads change it without a message. */
const REFRESH_MS = 2000;

interface RecordingSectionProps {
  /** The agent's tab the person is looking at. */
  page: number;
  /** The person holds the tab right now. */
  holding: boolean;
}

/**
 * The recording of an agent's tab, above the page. It shows only when there is something to do or
 * to know: the person holds the tab, a recording or draft is there, or the agent cannot read the page.
 */
export function RecordingSection({ page, holding }: RecordingSectionProps) {
  const [state, setState] = useState<RecordingState | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  const [chosenBot, setChosenBot] = useState<string | null>(null);
  const bots = useBotsStore((store) => store.bots);
  const loadBots = useBotsStore((store) => store.load);

  const refresh = useCallback(async () => {
    try {
      setState(await unwrap(commands.browserPageRecordingState(page)));
    } catch (error) {
      setFailure(errorMessage(error));
    }
  }, [page]);

  useEffect(() => {
    // The first read waits one turn, so the effect itself never sets state.
    const first = window.setTimeout(() => void refresh(), 0);
    const timer = window.setInterval(() => void refresh(), REFRESH_MS);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(timer);
    };
  }, [refresh, holding]);

  const needsBots = state !== null && botChoiceNeeded(state.bot);
  useEffect(() => {
    if (needsBots && bots === null) {
      loadBots().catch((error: unknown) => setFailure(errorMessage(error)));
    }
  }, [needsBots, bots, loadBots]);

  /** Runs one of the person's own actions, then reads the state again. */
  const act = async (action: () => Promise<unknown>) => {
    setFailure(null);
    setSaved(null);
    try {
      await action();
      await refresh();
    } catch (error) {
      setFailure(errorMessage(error));
    }
  };

  const save = (draft: SkillDraft, bot: string) =>
    act(async () => {
      await unwrap(
        commands.browserPageRecordingSaveSkill(
          page,
          bot,
          draft.name,
          draft.description,
          draft.body,
        ),
      );
      setSaved(copy.browser.recording.saved(draft.name));
    });

  const relevant =
    state !== null &&
    (holding || state.status !== "idle" || !state.agentReadsPage);
  if (!relevant && failure === null) return null;

  return (
    <div className="max-h-96 shrink-0 overflow-y-auto border-b border-hairline bg-sidebar">
      {state !== null && relevant && (
        <RecordingPanel
          // A new recording or draft starts its form fresh; the same one keeps what was typed.
          key={`${state.status}:${state.markdown ?? ""}`}
          status={state.status}
          markdown={state.markdown ?? ""}
          agentReadsPage={state.agentReadsPage}
          holding={holding}
          bot={state.bot}
          bots={bots}
          chosenBot={chosenBot}
          onChooseBot={setChosenBot}
          onStart={() =>
            void act(() => unwrap(commands.browserPageRecordingStart(page)))
          }
          onStop={() =>
            void act(() => unwrap(commands.browserPageRecordingStop(page)))
          }
          onDiscard={() =>
            void act(() => unwrap(commands.browserPageRecordingDiscard(page)))
          }
          onSave={(draft, bot) => void save(draft, bot)}
          onShare={() =>
            void act(() => unwrap(commands.browserPageShare(page)))
          }
        />
      )}
      {failure !== null && (
        <p role="alert" className="px-3 pb-2 text-meta text-destructive">
          {failure}
        </p>
      )}
      {saved !== null && (
        <p aria-live="polite" className="px-3 pb-2 text-meta text-foreground">
          {saved}
        </p>
      )}
    </div>
  );
}
