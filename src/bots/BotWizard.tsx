import { useEffect, useState, type FormEvent } from "react";

import { commands, type RemoteHost } from "@/bindings";
import { useDialogStore } from "@/dialog-store";
import { useHomeBotsStore } from "@/bots/home-bots-store";
import { AvatarStudio } from "@/bots/studio/AvatarStudio";
import { BotModelPicker } from "@/bots/BotModelPicker";
import { EnginePicker } from "@/bots/EnginePicker";
import {
  EMPTY_DRAFT,
  WIZARD_STEPS,
  canAdvance,
  toNewBot,
  type WizardDraft,
  type WizardStep,
} from "@/bots/bot-wizard";
import { useBotsStore } from "@/bots/bots-store";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { unwrapRemote } from "@/remote/remote-result";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

/** The select's value for a bot that stays here; a host is its id. */
const LOCAL = "local";

/** Makes a bot in a few steps, like an onboarding. The new bot is picked as soon as it exists. */
export function BotWizard() {
  const askBotWizard = useDialogStore((state) => state.askBotWizard);
  const create = useBotsStore((state) => state.create);
  const [step, setStep] = useState<WizardStep>("name");
  const [draft, setDraft] = useState<WizardDraft>(EMPTY_DRAFT);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const createOnHost = useBotsStore((state) => state.createOnHost);
  const [host, setHost] = useState(LOCAL);
  const [hosts, setHosts] = useState<RemoteHost[]>([]);
  useEffect(() => {
    let live = true;
    // Without the list there is only this computer.
    void unwrapRemote(commands.remoteHosts()).then(
      (found) => live && setHosts(found),
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);

  const text = copy.bots.wizard;
  const index = WIZARD_STEPS.indexOf(step);
  const last = index === WIZARD_STEPS.length - 1;
  const ready = canAdvance(step, draft);

  function change(next: Partial<WizardDraft>) {
    setDraft((current) => ({ ...current, ...next }));
  }

  function back() {
    const previous = WIZARD_STEPS[index - 1];
    if (previous) setStep(previous);
  }

  async function next(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!ready || saving) return;
    const following = WIZARD_STEPS[index + 1];
    if (following) {
      setStep(following);
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const created =
        host === LOCAL
          ? await create(toNewBot(draft))
          : await createOnHost(host, toNewBot(draft));
      // Picking it in the store does not put its chat in the centre; the Home does.
      useHomeBotsStore.getState().show(created.id);
      askBotWizard(false);
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && askBotWizard(false)}>
      <DialogContent
        className={cn(
          "max-h-[calc(100dvh-2rem)] overflow-y-auto",
          step === "look" ? "sm:max-w-3xl" : "sm:max-w-md",
        )}
      >
        <DialogHeader>
          <DialogTitle>{text.title}</DialogTitle>
          <DialogDescription>
            {text.stepOf(index + 1, WIZARD_STEPS.length)}
          </DialogDescription>
        </DialogHeader>

        <ol className="flex gap-1" aria-label={text.title}>
          {WIZARD_STEPS.map((candidate, position) => (
            <li
              key={candidate}
              aria-current={candidate === step ? "step" : undefined}
              className={cn(
                "h-1 flex-1 rounded-full",
                position <= index ? "bg-foreground" : "bg-muted",
              )}
            >
              <span className="sr-only">{text.steps[candidate]}</span>
            </li>
          ))}
        </ol>

        <form onSubmit={(event) => void next(event)} className="grid gap-4">
          {step === "name" && <NameStep draft={draft} onChange={change} />}
          {step === "name" && hosts.length > 0 && (
            <label className="grid gap-1.5 text-meta text-muted-foreground">
              {text.name.machine}
              <Select
                value={host}
                onValueChange={(next) => {
                  setHost(next);
                  // A host runs its own Claude Code.
                  if (next !== LOCAL && draft.provider !== "claude")
                    change({ provider: "claude", model: "" });
                }}
              >
                <SelectTrigger className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent position="popper" align="start">
                  <SelectItem value={LOCAL}>
                    {text.name.thisComputer}
                  </SelectItem>
                  {hosts.map((option) => (
                    <SelectItem key={option.id} value={option.id}>
                      {option.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </label>
          )}
          {step === "look" && (
            <div className="grid gap-4">
              <StepTitle title={text.look.title} body={text.look.body} />
              <AvatarStudio
                name={draft.name.trim()}
                seed={draft.name.trim()}
                color={draft.color}
                face={draft.face}
                onChange={(face) => change({ face })}
              />
            </div>
          )}
          {step === "engine" && (
            <EngineStep
              draft={draft}
              onChange={change}
              onHost={host !== LOCAL}
            />
          )}
          {step === "instructions" && (
            <InstructionsStep draft={draft} onChange={change} />
          )}
          {step === "review" && <ReviewStep draft={draft} />}

          {error && (
            <p role="alert" className="text-meta text-destructive">
              {text.createFailed}: {error}
            </p>
          )}

          <DialogFooter>
            {index > 0 && (
              <Button type="button" variant="outline" onClick={back}>
                {text.back}
              </Button>
            )}
            <Button type="submit" disabled={!ready || saving}>
              {last ? text.add : text.next}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

interface StepProps {
  draft: WizardDraft;
  onChange: (change: Partial<WizardDraft>) => void;
}

function NameStep({ draft, onChange }: StepProps) {
  const text = copy.bots.wizard;
  return (
    <div className="grid gap-4">
      <StepTitle title={text.name.title} body={text.name.body} />
      <label className="grid gap-1.5 text-meta text-muted-foreground">
        {text.name.label}
        <Input
          value={draft.name}
          maxLength={40}
          placeholder={text.name.placeholder}
          autoFocus
          onChange={(event) => onChange({ name: event.target.value })}
        />
      </label>
      <label className="grid gap-1.5 text-meta text-muted-foreground">
        {text.name.team}
        <Input
          value={draft.team}
          maxLength={24}
          placeholder={text.name.teamPlaceholder}
          onChange={(event) => onChange({ team: event.target.value })}
        />
      </label>
    </div>
  );
}

function EngineStep({
  draft,
  onChange,
  onHost,
}: StepProps & { onHost: boolean }) {
  const text = copy.bots.wizard;
  return (
    <div className="grid gap-4">
      <StepTitle title={text.engine.title} body={text.engine.body} />
      {onHost ? (
        <p className="text-meta text-muted-foreground">{text.engine.onHost}</p>
      ) : (
        <EnginePicker
          value={draft.provider}
          onChange={(provider) => {
            if (provider !== draft.provider) onChange({ provider, model: "" });
          }}
        />
      )}
      <BotModelPicker
        provider={draft.provider}
        value={draft.model}
        onChange={(model) => onChange({ model })}
      />
    </div>
  );
}

function InstructionsStep({ draft, onChange }: StepProps) {
  const text = copy.bots.wizard;
  return (
    <div className="grid gap-4">
      <StepTitle
        title={text.instructions.title}
        body={text.instructions.body}
      />
      <label className="grid gap-1.5 text-meta text-muted-foreground">
        {text.instructions.label}
        <Textarea
          value={draft.instructions}
          rows={8}
          maxLength={24_000}
          placeholder={text.instructions.placeholder}
          autoFocus
          onChange={(event) => onChange({ instructions: event.target.value })}
        />
        <span>{text.instructions.hint}</span>
      </label>
    </div>
  );
}

function ReviewStep({ draft }: { draft: WizardDraft }) {
  const text = copy.bots.wizard;
  const rows: [string, string][] = [
    [text.review.name, draft.name.trim()],
    [text.review.engine, copy.bots.providers[draft.provider]],
    [text.review.model, draft.model.trim() || text.engine.modelPlaceholder],
  ];
  return (
    <div className="grid gap-4">
      <StepTitle title={text.review.title} body={text.review.body} />
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 text-ui">
        {rows.map(([label, value]) => (
          <div key={label} className="contents">
            <dt className="text-meta text-muted-foreground">{label}</dt>
            <dd className="min-w-0 truncate">{value}</dd>
          </div>
        ))}
        <dt className="text-meta text-muted-foreground">
          {text.review.instructions}
        </dt>
        <dd className="max-h-40 min-w-0 overflow-y-auto whitespace-pre-wrap">
          {draft.instructions.trim()}
        </dd>
      </dl>
    </div>
  );
}

function StepTitle({ title, body }: { title: string; body: string }) {
  return (
    <div>
      <h3 className="text-ui font-medium">{title}</h3>
      <p className="mt-0.5 text-meta text-muted-foreground">{body}</p>
    </div>
  );
}
