import { useState, type FormEvent } from "react";
import { toast } from "sonner";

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
import { errorMessage } from "@/lib/error-message";
import { nextAgentName } from "@/team/agent-options";
import { teamBackend } from "@/team/team-backend";
import type { TeamAgent } from "@/team/team-fixtures";
import { linkedMemberIds } from "@/team/team-note-links";
import { agentNameOf, useTeamMembers, useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

const text = copy.team.agentSettings;

export function TeamAgentSettings() {
  const editing = useTeamStore((state) => state.editingAgentId);
  const member = useTeamMembers().find(({ id }) => id === editing);
  return member?.kind === "agent" && member.harness ? (
    <Settings
      key={member.id}
      member={member}
      label={agentNameOf(member.harness)}
    />
  ) : null;
}

function Settings({ member, label }: { member: TeamAgent; label: string }) {
  const { id, worktree } = member;
  // Rename and instructions are node-local. Keep the link stable through subsequent renames.
  const name = text.note(id);
  const links = useTeamStore((state) => state.noteLinks);
  const linked = linkedMemberIds(links, worktree, name);
  const shared = linked.some((other) => other !== id);
  const note = useTeamStore((state) =>
    state.notes.find(
      (item) => item.worktree === worktree && item.name === name,
    ),
  );
  const members = useTeamMembers();
  const fallback = nextAgentName(
    label,
    members.filter((item) => item.id !== id),
  );
  const [role, setRole] = useState(member.role);
  const [expected, setExpected] = useState(note?.body ?? null);
  const [body, setBody] = useState(linked.includes(id) ? (expected ?? "") : "");
  const [busy, setBusy] = useState(false);
  const close = () => {
    if (useTeamStore.getState().editingAgentId === id)
      useTeamStore.setState({ editingAgentId: null });
  };

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    try {
      const next = role.trim() || fallback;
      if (next !== member.role) await teamBackend.setRole(id, next);
      if (!shared) {
        if (body.trim()) {
          if (body !== expected) {
            if (!(await teamBackend.saveNote(worktree, name, expected, body))) {
              toast.warning(copy.team.note.moved);
              return;
            }
            if (expected === null)
              useTeamStore.getState().setNoteOnMap(worktree, name, false);
            setExpected(body);
          }
          if (!linked.includes(id))
            await teamBackend.linkNote(worktree, name, id);
        } else if (linked.includes(id)) {
          // Unlink, never delete a note the user could still have open in Notes.
          await teamBackend.unlinkNote(worktree, name, id);
        }
      }
      close();
    } catch (error) {
      toast.error(errorMessage(error));
    } finally {
      await useTeamStore.getState().load();
      setBusy(false);
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next && !busy) close();
      }}
    >
      <DialogContent className="sm:max-w-md" showCloseButton={!busy}>
        <DialogHeader>
          <DialogTitle>{text.title}</DialogTitle>
          <DialogDescription>{label}</DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="grid gap-4">
          <div className="grid gap-2">
            <Label htmlFor="team-agent-name">{text.name}</Label>
            <Input
              id="team-agent-name"
              maxLength={40}
              placeholder={fallback}
              disabled={busy}
              value={role}
              onChange={(event) => setRole(event.target.value)}
            />
          </div>
          <div className="grid gap-2">
            <Label htmlFor="team-agent-instructions">{text.instructions}</Label>
            <Textarea
              id="team-agent-instructions"
              aria-describedby="team-agent-hint"
              value={body}
              disabled={busy || shared}
              className="min-h-24 max-h-[32vh]"
              maxLength={20000}
              onChange={(event) => setBody(event.target.value)}
              placeholder={text.example}
            />
            <p
              id="team-agent-hint"
              className="text-nested text-muted-foreground"
            >
              {shared ? text.linked : text.hint}
            </p>
          </div>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={close}
            >
              {copy.team.add.cancel}
            </Button>
            <Button type="submit" disabled={busy}>
              {text.save}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
