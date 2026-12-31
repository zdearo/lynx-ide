import { useEffect, useState, type FormEvent } from "react";

import { useAgentCatalogStore } from "@/agents/agent-catalog-store";
import { commands, type CommitMessageAgent } from "@/bindings";
import { readMood, readShape } from "@/bots/bot-face";
import type { Editing } from "@/bots/studio/editors";
import { useChatStore } from "@/chat/chat-store";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

type Drafter = Exclude<CommitMessageAgent, "auto">;
const DRAFTERS: readonly Drafter[] = ["claude", "codex", "opencode"];
const DEFAULT_MODEL = "default";

/** An agent's answer is untrusted text: only what passes the checks is opened in the editor. */
function read(kind: "shape" | "mood", answer: string): Editing | null {
  if (kind === "mood") {
    const draft = readMood(answer);
    return draft && { kind, draft, replace: false };
  }
  const shape = readShape(answer);
  return shape.ok ? { kind, draft: shape.value, replace: false } : null;
}

/** A shape or a mood drawn from a description, by an agent installed on this computer. */
export function DraftForm({
  kind,
  onDrawn,
}: {
  kind: "shape" | "mood";
  onDrawn: (draft: Editing) => void;
}) {
  const text = copy.bots.studio;
  const entries = useAgentCatalogStore((state) => state.entries);
  const loadCatalog = useAgentCatalogStore((state) => state.load);
  const installed = DRAFTERS.filter((agent) =>
    entries?.some((entry) => entry.harness === agent && entry.found),
  );
  const [picked, setPicked] = useState<Drafter | null>(null);
  const agent = picked ?? installed[0];
  const models = useChatStore((state) =>
    agent ? state.models[agent] : undefined,
  );
  const [model, setModel] = useState(DEFAULT_MODEL);
  const [description, setDescription] = useState("");
  const [generating, setGenerating] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => void loadCatalog().catch(() => {}), [loadCatalog]);
  useEffect(() => {
    if (agent) void useChatStore.getState().loadModels(agent);
  }, [agent]);

  async function generate(event?: FormEvent) {
    event?.preventDefault();
    if (!agent || !description.trim() || generating) return;
    setGenerating(true);
    setError(null);
    try {
      const answer = await unwrap(
        commands.avatarDraft(
          kind,
          agent,
          model === DEFAULT_MODEL ? null : model,
          description,
        ),
      );
      const drawn = read(kind, answer);
      if (drawn) onDrawn(drawn);
      else setError(text.invalid);
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setGenerating(false);
    }
  }

  if (entries && installed.length === 0)
    return <p className="text-meta text-muted-foreground">{text.noAgent}</p>;
  return (
    <form className="grid gap-2" onSubmit={(event) => void generate(event)}>
      <div className="flex gap-2">
        <Input
          aria-label={text.describe[kind]}
          value={description}
          maxLength={500}
          placeholder={text.describe[kind]}
          className="min-w-0 flex-1"
          onChange={(event) => setDescription(event.target.value)}
        />
        <Button
          type="submit"
          disabled={!agent || !description.trim() || generating}
        >
          {generating ? text.generating : text.generate}
        </Button>
      </div>
      {/* The choice of agent matters once there is something to draw. */}
      {description && (
        <div className="flex flex-wrap gap-2">
          <Select
            value={agent ?? ""}
            onValueChange={(next) => {
              setPicked(next as Drafter);
              setModel(DEFAULT_MODEL);
            }}
          >
            <SelectTrigger aria-label={text.agent} className="w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              {installed.map((option) => (
                <SelectItem key={option} value={option}>
                  {copy.settings.git.agent[option]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Select value={model} onValueChange={setModel}>
            <SelectTrigger aria-label={text.model} className="w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem value={DEFAULT_MODEL}>{text.defaultModel}</SelectItem>
              {models?.map((option) => (
                <SelectItem key={option.id} value={option.id}>
                  {option.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      )}
      {error && (
        <div role="alert" className="flex items-center gap-2">
          <p className="min-w-0 flex-1 break-words text-meta text-destructive">
            {error}
          </p>
          <Button
            type="button"
            variant="outline"
            onClick={() => void generate()}
          >
            {text.retry}
          </Button>
        </div>
      )}
    </form>
  );
}
