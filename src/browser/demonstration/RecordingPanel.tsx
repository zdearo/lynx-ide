import { useState } from "react";

import type { BotSummary } from "@/bindings";
import {
  agentReadingNote,
  botChoiceNeeded,
  canDiscard,
  canSave,
  canStartRecording,
  canStopRecording,
  skillDraftProblem,
  targetBot,
  type RecordingStatus,
  type SkillDraft,
} from "@/browser/demonstration/recording";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { copy } from "@/ui-copy";

interface RecordingPanelProps {
  status: RecordingStatus;
  /** The steps the last recording stopped kept, as the Markdown the person reviews and edits. */
  markdown: string;
  /** Whether the agent may read this tab now. Until the person shares it, it may not. */
  agentReadsPage: boolean;
  /** The person holds the tab: only then can they record what they do on it. */
  holding: boolean;
  /** The bot the tab belongs to. Null for a worktree tab, which needs a bot chosen below. */
  bot: string | null;
  /** The bots the skill can go to, as the bots list gives them; null until it is loaded. */
  bots: BotSummary[] | null;
  chosenBot: string | null;
  onChooseBot: (id: string) => void;
  onStart: () => void;
  onStop: () => void;
  onDiscard: () => void;
  /** Saves the reviewed steps as a skill of the bot. Nothing is kept before this is called. */
  onSave: (draft: SkillDraft, bot: string) => void;
  /** The person's own action: the agent may read the page again. */
  onShare: () => void;
}

/**
 * Records what the person does on a tab they hold, and reviews it before it is kept as a bot's skill.
 * Shows, in words, whether the agent may read the tab, and what a recording keeps.
 */
export function RecordingPanel({
  status,
  markdown,
  agentReadsPage,
  holding,
  bot,
  bots,
  chosenBot,
  onChooseBot,
  onStart,
  onStop,
  onDiscard,
  onSave,
  onShare,
}: RecordingPanelProps) {
  const text = copy.browser.recording;
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  // Null until the person edits: the steps show what was recorded, and their edits win after that.
  const [edited, setEdited] = useState<string | null>(null);
  const body = edited ?? markdown;
  const draft: SkillDraft = { name, description, body };
  const target = targetBot(bot, chosenBot);
  const problem = status === "draft" ? skillDraftProblem(draft) : null;

  return (
    <section aria-labelledby="recording-title" className="grid gap-2">
      <div className="flex items-center justify-between gap-2">
        <h3 id="recording-title" className="text-ui font-semibold">
          {text.title}
        </h3>
        {agentReadingNote(agentReadsPage) === "waits" && (
          <Button size="sm" variant="outline" onClick={onShare}>
            {text.share}
          </Button>
        )}
      </div>
      <p className="text-meta text-foreground">
        {agentReadingNote(agentReadsPage) === "reads" ? text.reads : text.waits}
      </p>
      <p className="text-meta text-muted-foreground">{text.limits}</p>

      {status === "idle" && (
        <>
          <p className="text-nested text-muted-foreground">{text.idle}</p>
          <div>
            <Button
              size="sm"
              disabled={!holding || !canStartRecording(status)}
              onClick={onStart}
            >
              {text.start}
            </Button>
          </div>
        </>
      )}

      {status === "recording" && (
        <>
          <p aria-live="polite" className="text-nested text-muted-foreground">
            {text.running}
          </p>
          <div className="flex gap-2">
            <Button
              size="sm"
              disabled={!canStopRecording(status)}
              onClick={onStop}
            >
              {text.stop}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={!canDiscard(status)}
              onClick={onDiscard}
            >
              {text.discard}
            </Button>
          </div>
        </>
      )}

      {status === "draft" && (
        <>
          <div className="grid gap-1">
            <h4 className="text-ui font-semibold">{text.reviewTitle}</h4>
            <p className="text-nested text-muted-foreground">
              {text.reviewBody}
            </p>
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="skill-name">{text.nameLabel}</Label>
            <Input
              id="skill-name"
              value={name}
              aria-describedby="skill-name-help"
              aria-invalid={problem === "name" || undefined}
              onChange={(event) => setName(event.target.value)}
              spellCheck={false}
            />
            <p id="skill-name-help" className="text-meta text-muted-foreground">
              {text.nameHelp}
            </p>
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="skill-description">{text.descriptionLabel}</Label>
            <Input
              id="skill-description"
              value={description}
              aria-invalid={problem === "description" || undefined}
              onChange={(event) => setDescription(event.target.value)}
            />
          </div>
          {botChoiceNeeded(bot) && (
            <div className="grid gap-1.5">
              <Label htmlFor="skill-bot">{text.botLabel}</Label>
              {bots !== null && bots.length === 0 ? (
                <p className="text-meta text-muted-foreground">{text.noBots}</p>
              ) : (
                <Select
                  value={chosenBot ?? undefined}
                  onValueChange={onChooseBot}
                >
                  <SelectTrigger id="skill-bot" className="w-full">
                    <SelectValue placeholder={text.botChoose} />
                  </SelectTrigger>
                  <SelectContent>
                    {(bots ?? []).map((item) => (
                      <SelectItem key={item.id} value={item.id}>
                        {item.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            </div>
          )}
          <div className="grid gap-1.5">
            <Label htmlFor="skill-steps">{text.stepsLabel}</Label>
            <Textarea
              id="skill-steps"
              value={body}
              rows={10}
              className="font-mono text-ui"
              aria-invalid={problem === "body" || undefined}
              onChange={(event) => setEdited(event.target.value)}
            />
          </div>
          {problem !== null && (
            <p className="text-meta text-destructive">
              {text.problem[problem]}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              disabled={!canSave(status, draft, target)}
              onClick={() => {
                if (target !== null) onSave(draft, target);
              }}
            >
              {text.save}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={!canDiscard(status)}
              onClick={onDiscard}
            >
              {text.discard}
            </Button>
          </div>
        </>
      )}
    </section>
  );
}
