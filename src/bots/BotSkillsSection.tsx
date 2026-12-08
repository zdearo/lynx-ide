import { useEffect, useState } from "react";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { PlusIcon, XIcon } from "@/components/icons/line-icons";
import { toast } from "sonner";

import { commands, type BotSkill } from "@/bindings";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { DetailRow } from "@/bots/DetailSection";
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
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/** A compact skills row that opens a dialog to inspect, add and remove skills. */
export function BotSkillsSection({ botId }: { botId: string }) {
  const [skills, setSkills] = useState<BotSkill[] | null>(null);
  const [open, setOpen] = useState(false);
  const text = copy.bots.skills;

  useEffect(() => {
    let current = true;
    unwrap(commands.botsSkills(botId))
      .then((found) => {
        if (current) setSkills(found);
      })
      .catch((error: unknown) =>
        toast.error(text.loadFailed, { description: errorMessage(error) }),
      );
    return () => {
      current = false;
    };
  }, [botId, text.loadFailed]);

  async function add() {
    try {
      const chosen = await pickFolder({ directory: true, multiple: false });
      if (typeof chosen !== "string") return;
      setSkills(await unwrap(commands.botsSkillAdd(botId, chosen)));
    } catch (error) {
      toast.error(text.addFailed, { description: errorMessage(error) });
    }
  }

  async function remove(name: string) {
    try {
      setSkills(await unwrap(commands.botsSkillRemove(botId, name)));
    } catch (error) {
      toast.error(text.removeFailed, { description: errorMessage(error) });
    }
  }

  const summary = skills === null ? text.loading : text.assigned(skills.length);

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
          {skills === null ? (
            <p className="text-ui text-muted-foreground">{text.loading}</p>
          ) : skills.length === 0 ? (
            <p className="rounded-md border border-dashed border-border px-3 py-6 text-center text-ui text-muted-foreground">
              {text.none}
            </p>
          ) : (
            <ul role="list" aria-label={text.title} className="grid gap-1">
              {skills.map((skill) => (
                <DetailRow
                  key={skill.name}
                  title={skill.name}
                  subtitle={skill.description}
                  action={
                    <TooltipIconButton
                      label={text.removeLabel(skill.name)}
                      onClick={() => void remove(skill.name)}
                    >
                      <XIcon />
                    </TooltipIconButton>
                  }
                />
              ))}
            </ul>
          )}
          <DialogFooter>
            <Button variant="outline" onClick={() => setOpen(false)}>
              {text.close}
            </Button>
            <Button onClick={() => void add()}>
              <PlusIcon />
              {text.add}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
