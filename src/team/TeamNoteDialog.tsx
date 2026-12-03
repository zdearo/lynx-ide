import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { TeamNoteCreate } from "@/team/TeamNoteCreate";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

const text = copy.team.note;

export function TeamNoteDialog({ worktree }: { worktree: string }) {
  const stop = () => useTeamStore.getState().stopNote();

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) stop();
      }}
    >
      <DialogContent className="max-h-[90dvh] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{text.create}</DialogTitle>
          <DialogDescription>{text.createDescription}</DialogDescription>
        </DialogHeader>
        <TeamNoteCreate
          worktree={worktree}
          fromMap
          onClose={stop}
          onCreated={stop}
        />
      </DialogContent>
    </Dialog>
  );
}
