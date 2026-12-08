import { useEffect, useState } from "react";
import { toast } from "sonner";

import { commands, type MemoryView } from "@/bindings";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/** A compact memory row that opens an editor for the bot's saved notes. */
export function BotMemorySection({ botId }: { botId: string }) {
  const [memory, setMemory] = useState<MemoryView | null>(null);
  const [draft, setDraft] = useState("");
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const text = copy.bots.memory;

  useEffect(() => {
    let current = true;
    unwrap(commands.botsMemory(botId))
      .then((view) => {
        if (!current) return;
        setMemory(view);
        setDraft(view.text);
      })
      .catch((error: unknown) =>
        toast.error(text.loadFailed, { description: errorMessage(error) }),
      );
    return () => {
      current = false;
    };
  }, [botId, text.loadFailed]);

  async function save() {
    if (saving || memory === null || draft === memory.text) return;
    setSaving(true);
    try {
      const saved = await unwrap(commands.botsMemorySave(botId, draft));
      setMemory(saved);
      setDraft(saved.text);
      setOpen(false);
    } catch (error) {
      toast.error(text.saveFailed, { description: errorMessage(error) });
    } finally {
      setSaving(false);
    }
  }

  const summary = memory === null ? text.loading : text.saved(memory.lines);

  return (
    <>
      <BotConfigRow
        label={text.title}
        summary={summary}
        onClick={() => setOpen(true)}
      />
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>{text.title}</DialogTitle>
            <DialogDescription>{text.hint}</DialogDescription>
          </DialogHeader>
          <Textarea
            value={draft}
            rows={10}
            maxLength={256 * 1024}
            aria-label={text.title}
            placeholder={text.placeholder}
            className="font-mono text-meta"
            autoFocus
            onChange={(event) => setDraft(event.target.value)}
          />
          {memory && (
            <p className="text-meta text-muted-foreground">
              {text.loaded(memory.loadedLines, memory.maxLines)}
            </p>
          )}
          <DialogFooter>
            <Button variant="outline" onClick={() => setOpen(false)}>
              {text.close}
            </Button>
            <Button
              disabled={saving || memory === null || draft === memory.text}
              onClick={() => void save()}
            >
              {text.save}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
