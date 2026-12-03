import { useId, useState, type FormEvent } from "react";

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
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

const text = copy.team.note;

// A dismissed dialog loses no typed text during this run. Drafts stay with their worktree.
const drafts = new Map<string, { name: string; body: string }>();

export function TeamNoteDialog({ worktree }: { worktree: string }) {
  const nameId = useId();
  const bodyId = useId();
  const [name, setName] = useState(() => drafts.get(worktree)?.name ?? "");
  const [body, setBody] = useState(() => drafts.get(worktree)?.body ?? "");
  const pinToMap = useTeamStore((state) => state.createNoteOnMap);
  const [saving, setSaving] = useState(false);

  const close = () => {
    if (!saving) useTeamStore.getState().stopNote();
  };

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (saving || !name.trim()) return;
    setSaving(true);
    try {
      const normalized = name.trim();
      const team = useTeamStore.getState();
      if (
        (await team.saveNote(worktree, normalized, null, body, {
          pinToMap,
        })) !== "saved"
      )
        return;
      drafts.delete(worktree);
      if (
        !pinToMap &&
        useWorkspaceStore.getState().selectedWorktreePath === worktree
      ) {
        team.selectNote(
          { worktree, name: normalized },
          { revealContext: false },
        );
      }
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{text.create}</DialogTitle>
          <DialogDescription className="sr-only">
            {text.createDescription}
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="grid gap-4">
          <div className="grid gap-1.5">
            <Label htmlFor={nameId}>{text.nameLabel}</Label>
            <Input
              id={nameId}
              value={name}
              onChange={(event) => {
                const name = event.target.value;
                setName(name);
                drafts.set(worktree, { name, body });
              }}
              maxLength={60}
              required
              disabled={saving}
            />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor={bodyId}>{text.bodyLabel}</Label>
            <Textarea
              id={bodyId}
              value={body}
              onChange={(event) => {
                const body = event.target.value;
                setBody(body);
                drafts.set(worktree, { name, body });
              }}
              className="min-h-24 max-h-64"
              disabled={saving}
            />
          </div>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              onClick={close}
              disabled={saving}
            >
              {text.cancel}
            </Button>
            <Button type="submit" disabled={saving || !name.trim()}>
              {text.createSubmit}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
