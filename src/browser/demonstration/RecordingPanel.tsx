import {
  EyeIcon,
  EyeSlashIcon,
  RecordIcon,
  StopIcon,
} from "@phosphor-icons/react";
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
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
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
  // A problem is shown only after the person has typed: an empty form is not yet wrong.
  const [touched, setTouched] = useState(false);
  const body = edited ?? markdown;
  const draft: SkillDraft = { name, description, body };
  const target = targetBot(bot, chosenBot);
  const problem =
    status === "draft" && touched ? skillDraftProblem(draft) : null;
  const reads = agentReadingNote(agentReadsPage) === "reads";

  return (
    <section aria-labelledby="recording-title">
      <h3 id="recording-title" className="sr-only">
        {text.title}
      </h3>
      <div className="flex h-9 items-center gap-2 px-3">
        <p className="flex min-w-0 items-center gap-1.5 text-meta text-muted-foreground">
          {reads ? (
            <EyeIcon aria-hidden className="size-3.5 shrink-0" />
          ) : (
            <EyeSlashIcon aria-hidden className="size-3.5 shrink-0" />
          )}
          <span className="truncate">{reads ? text.reads : text.waits}</span>
        </p>
        {!reads && (
          <Button
            size="xs"
            variant="outline"
            className="shrink-0"
            onClick={onShare}
          >
            {text.share}
          </Button>
        )}

        <div className="ml-auto flex shrink-0 items-center gap-1">
          {status === "idle" && (
            <Tooltip>
              <TooltipTrigger asChild>
                {/* A disabled button gets no pointer events: the wrapper keeps the reason on hover. */}
                <span tabIndex={holding ? undefined : 0}>
                  <Button
                    size="xs"
                    variant="outline"
                    disabled={!holding || !canStartRecording(status)}
                    onClick={onStart}
                  >
                    <RecordIcon
                      weight="fill"
                      className="text-destructive"
                      aria-hidden
                    />
                    {text.start}
                  </Button>
                </span>
              </TooltipTrigger>
              <TooltipContent className="max-w-72">
                {holding ? text.idle : text.needsHold} {text.limits}
              </TooltipContent>
            </Tooltip>
          )}

          {status === "recording" && (
            <>
              <span
                aria-live="polite"
                title={text.limits}
                className="mr-1 flex items-center gap-1.5 text-meta text-foreground"
              >
                <span
                  aria-hidden
                  className="size-2 animate-pulse rounded-full bg-destructive motion-reduce:animate-none"
                />
                {text.running}
              </span>
              <Button
                size="xs"
                variant="outline"
                disabled={!canStopRecording(status)}
                onClick={onStop}
              >
                <StopIcon weight="fill" aria-hidden />
                {text.stop}
              </Button>
              <Button
                size="xs"
                variant="ghost"
                disabled={!canDiscard(status)}
                onClick={onDiscard}
              >
                {text.discard}
              </Button>
            </>
          )}
        </div>
      </div>

      {status === "draft" && (
        <form
          aria-label={text.reviewTitle}
          className="grid max-w-3xl gap-3 px-3 pt-1 pb-3"
          onSubmit={(event) => {
            event.preventDefault();
            setTouched(true);
            if (target !== null && canSave(status, draft, target)) {
              onSave(draft, target);
            }
          }}
        >
          <div className="grid grid-cols-2 gap-3 max-[700px]:grid-cols-1">
            <div className="grid content-start gap-1.5">
              <Label htmlFor="skill-name" className="text-meta">
                {text.nameLabel}
              </Label>
              <Input
                id="skill-name"
                value={name}
                className="h-7 font-mono text-ui"
                aria-describedby="skill-name-help"
                aria-invalid={problem === "name" || undefined}
                onChange={(event) => {
                  setTouched(true);
                  setName(event.target.value);
                }}
                spellCheck={false}
              />
              <p
                id="skill-name-help"
                className="text-meta text-muted-foreground"
              >
                {text.nameHelp}
              </p>
            </div>
            <div className="grid content-start gap-1.5">
              <Label htmlFor="skill-description" className="text-meta">
                {text.descriptionLabel}
              </Label>
              <Input
                id="skill-description"
                value={description}
                className="h-7 text-ui"
                aria-invalid={problem === "description" || undefined}
                onChange={(event) => {
                  setTouched(true);
                  setDescription(event.target.value);
                }}
              />
            </div>
          </div>
          {botChoiceNeeded(bot) && (
            <div className="grid gap-1.5">
              <Label htmlFor="skill-bot" className="text-meta">
                {text.botLabel}
              </Label>
              {bots !== null && bots.length === 0 ? (
                <p className="text-meta text-muted-foreground">{text.noBots}</p>
              ) : (
                <Select
                  value={chosenBot ?? undefined}
                  onValueChange={onChooseBot}
                >
                  <SelectTrigger
                    id="skill-bot"
                    size="sm"
                    className="w-full text-ui"
                  >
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
            <Label htmlFor="skill-steps" className="text-meta">
              {text.stepsLabel}
            </Label>
            <Textarea
              id="skill-steps"
              value={body}
              rows={8}
              className="font-mono text-nested"
              aria-describedby="skill-steps-help"
              aria-invalid={problem === "body" || undefined}
              onChange={(event) => {
                setTouched(true);
                setEdited(event.target.value);
              }}
            />
            <p
              id="skill-steps-help"
              className="text-meta text-muted-foreground"
            >
              {text.limits}
            </p>
          </div>
          {problem !== null && (
            <p role="alert" className="text-meta text-destructive">
              {text.problem[problem]}
            </p>
          )}
          <div className="flex items-center justify-end gap-2">
            <span className="mr-auto text-meta text-muted-foreground">
              {text.reviewBody}
            </span>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              disabled={!canDiscard(status)}
              onClick={onDiscard}
            >
              {text.discard}
            </Button>
            <Button
              type="submit"
              size="sm"
              disabled={!canSave(status, draft, target)}
            >
              {text.save}
            </Button>
          </div>
        </form>
      )}
    </section>
  );
}
