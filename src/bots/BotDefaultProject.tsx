import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { commands, type Grant } from "@/bindings";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { isHostBot } from "@/bots/bots-store";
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
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

const NONE = "no-default-project";
const text = copy.bots.projectContext;

/** This is a routing preference, not the separate project-access grant. */
export function BotDefaultProject({ botId }: { botId: string }) {
  const repos = useWorkspaceStore((state) => state.repos);
  const onHost = isHostBot(botId);
  // A host's bot can default only to a project of its host that it was given.
  const [grants, setGrants] = useState<Grant[]>([]);
  const [saved, setSaved] = useState<string | null | undefined>();
  const [draft, setDraft] = useState(NONE);
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string>();
  const [loading, setLoading] = useState(false);
  const request = useRef(0);

  useEffect(() => {
    const ticket = ++request.current;
    unwrap(commands.botsDefaultProject(botId))
      .then((project) => {
        if (request.current === ticket) setSaved(project);
      })
      .catch(() => {
        // The settings can be opened again to retry.
      });
    return () => {
      request.current += 1;
    };
  }, [botId]);

  useEffect(() => {
    if (!onHost) return;
    let live = true;
    void unwrap(commands.botsGrants(botId)).then(
      (found) => live && setGrants(found),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [botId, onHost, open]);

  async function show() {
    setProblem(undefined);
    setOpen(true);
    setLoading(true);
    const ticket = ++request.current;
    try {
      const project = await unwrap(commands.botsDefaultProject(botId));
      if (request.current !== ticket) return;
      setSaved(project);
      setDraft(project ?? NONE);
    } catch (error) {
      if (request.current === ticket) {
        setProblem(errorMessage(error));
        setSaved(undefined);
      }
    } finally {
      if (request.current === ticket) setLoading(false);
    }
  }

  async function save() {
    const project = draft === NONE ? null : draft;
    setSaving(true);
    setProblem(undefined);
    try {
      await unwrap(commands.botsSetDefaultProject(botId, project));
      setSaved(project);
      setOpen(false);
    } catch (error) {
      setProblem(errorMessage(error));
      toast.error(text.saveFailed);
    } finally {
      setSaving(false);
    }
  }

  const eligible: Grant[] = onHost
    ? grants
    : repos.filter((repo) => !repo.missing);
  const eligibleDraft = eligible.some((repo) => repo.id === draft);
  const summary = saved
    ? (eligible.find((repo) => repo.id === saved)?.name ?? text.unavailable)
    : text.none;

  return (
    <>
      <BotConfigRow
        label={text.label}
        summary={summary}
        onClick={() => void show()}
      />
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{text.label}</DialogTitle>
            <DialogDescription>{text.hint}</DialogDescription>
          </DialogHeader>
          <Select
            value={draft}
            onValueChange={setDraft}
            disabled={saving || loading || saved === undefined}
          >
            <SelectTrigger className="w-full" aria-label={text.label}>
              <SelectValue placeholder={text.none} />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={NONE}>{text.none}</SelectItem>
              {draft !== NONE && !eligibleDraft && (
                <SelectItem value={draft} disabled>
                  {text.unavailable}
                </SelectItem>
              )}
              {eligible.map((repo) => (
                <SelectItem key={repo.id} value={repo.id}>
                  {repo.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          {problem && (
            <p role="alert" className="text-meta text-destructive">
              {problem}
            </p>
          )}
          <DialogFooter>
            <Button variant="outline" onClick={() => setOpen(false)}>
              {copy.bots.details.cancel}
            </Button>
            <Button
              disabled={
                saving ||
                loading ||
                saved === undefined ||
                (draft !== NONE && !eligibleDraft) ||
                (draft === NONE ? null : draft) === saved
              }
              onClick={() => void save()}
            >
              {copy.bots.details.save}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
