import { useState } from "react";
import { FilePlusIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { copy } from "@/ui-copy";

const text = copy.bots.home;
export const reportSavedEvent = "lynx-bot-report-saved";

export function SaveBotReport({
  botId,
  thread,
  message,
}: {
  botId: string;
  thread: string;
  message: string;
}) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  // Only a direct response has this exact origin. The server independently verifies the historical
  // message, bot, protection and completeness again when the user clicks Save.
  const prefix = `bot:${botId}:`;
  if (!thread.startsWith(prefix)) return null;
  const threadId = thread.slice(prefix.length);
  if (!/^[0-9a-f]{32}$/.test(threadId)) return null;

  const safeName = /^[a-z0-9-]{1,48}$/.test(name);
  async function save() {
    if (saving || !safeName) return;
    setSaving(true);
    setProblem(null);
    try {
      const result = await commands.botsHomeSaveReply(
        botId,
        threadId,
        message,
        name,
      );
      if (result.status === "ok") {
        window.dispatchEvent(
          new CustomEvent(reportSavedEvent, { detail: botId }),
        );
        setOpen(false);
        toast.success(text.reportSaved);
      } else {
        setProblem(
          result.error.kind === "confidential"
            ? text.reportConfidential
            : result.error.kind === "conflict"
              ? text.reportExists
              : text.reportSaveFailed,
        );
      }
    } catch {
      setProblem(text.reportSaveFailed);
    } finally {
      setSaving(false);
    }
  }

  return (
    <>
      <TooltipIconButton
        label={text.saveReport}
        className="text-muted-foreground opacity-0 transition-opacity group-hover:opacity-100 group-has-[:focus-visible]:opacity-100 focus-visible:opacity-100"
        data-bot-home-save-reply
        onClick={() => {
          setName("");
          setProblem(null);
          setOpen(true);
        }}
      >
        <FilePlusIcon />
      </TooltipIconButton>
      {open && (
        <Dialog
          open={open}
          onOpenChange={(next) => {
            if (!saving) setOpen(next);
          }}
        >
          <DialogContent className="sm:max-w-sm">
            <DialogHeader>
              <DialogTitle>{text.saveReport}</DialogTitle>
              <DialogDescription>{text.saveReportHint}</DialogDescription>
            </DialogHeader>
            <form
              onSubmit={(event) => {
                event.preventDefault();
                void save();
              }}
            >
              <label className="grid gap-2 text-ui">
                {text.reportName}
                <Input
                  autoFocus
                  value={name}
                  maxLength={48}
                  disabled={saving}
                  placeholder={text.reportNamePlaceholder}
                  onChange={(event) => setName(event.target.value)}
                />
                <span className="text-meta text-muted-foreground">
                  {text.reportNameHint}
                </span>
              </label>
              {problem && (
                <p role="alert" className="mt-2 text-meta text-destructive">
                  {problem}
                </p>
              )}
              <DialogFooter className="mt-4">
                <Button
                  type="button"
                  variant="outline"
                  disabled={saving}
                  onClick={() => setOpen(false)}
                >
                  {text.cancel}
                </Button>
                <Button type="submit" disabled={saving || !safeName}>
                  {saving ? text.saving : text.save}
                </Button>
              </DialogFooter>
            </form>
          </DialogContent>
        </Dialog>
      )}
    </>
  );
}
