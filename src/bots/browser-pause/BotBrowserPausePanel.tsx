import { Button } from "@/components/ui/button";
import {
  mayHaveHappened,
  personChoices,
  type PersonChoice,
  type PauseView,
} from "@/bots/browser-pause/browser-pause";
import { copy } from "@/ui-copy";

interface BotBrowserPausePanelProps {
  view: PauseView;
  /** The person's own press, one per choice. The bot has no way to press them. */
  onChoose: (choice: PersonChoice) => void;
}

/**
 * The bot's browser pause in its thread. Not mounted yet: it comes with the bots' router and the browser's
 * commands, in the integration window. It shows what is paused and what the person may do; it never
 * resumes on its own.
 */
export function BotBrowserPausePanel({
  view,
  onChoose,
}: BotBrowserPausePanelProps) {
  const text = copy.browser.botPause;
  const labels: Record<PersonChoice, string> = {
    resume: text.resume,
    linkNewTab: text.linkTab,
    discard: text.discard,
  };

  return (
    <section aria-labelledby="bot-pause-title" className="grid gap-2">
      <h3 id="bot-pause-title" className="text-ui font-semibold">
        {text.title}
      </h3>
      <p className="text-meta text-muted-foreground">
        {text.hostLine(view.host)}
      </p>
      <p className="text-nested text-foreground">{text[view.stage]}</p>
      {mayHaveHappened(view) && (
        <p className="text-meta text-muted-foreground">{text.maybeDone}</p>
      )}
      <div className="flex flex-wrap gap-2">
        {personChoices(view).map((choice) => (
          <Button
            key={choice}
            size="sm"
            variant={choice === "discard" ? "ghost" : "default"}
            onClick={() => onChoose(choice)}
          >
            {labels[choice]}
          </Button>
        ))}
      </div>
    </section>
  );
}
