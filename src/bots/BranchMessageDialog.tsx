import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { copy } from "@/ui-copy";

export type BranchMessageProps = {
  onOpenChange: (open: boolean) => void;
  /** Starts the branch. The dialog stays open until the parent closes it. */
  onConfirm: () => void;
  /** A branch is being written: nothing can be confirmed twice. */
  busy: boolean;
  /** The last attempt failed. */
  failed: boolean;
};

/// Asks the person to confirm a branch before it is written. It only shows and reports: the parent decides
/// what a confirmation does, so this does not know about the backend.
export function BranchMessageDialog({
  open,
  ...props
}: BranchMessageProps & { open: boolean }) {
  return (
    <Dialog open={open} onOpenChange={props.onOpenChange}>
      <DialogContent>
        <BranchMessageContent {...props} />
      </DialogContent>
    </Dialog>
  );
}

/// The text and the buttons of the dialog, apart from the portal that holds them.
export function BranchMessageContent({
  onOpenChange,
  onConfirm,
  busy,
  failed,
}: BranchMessageProps) {
  return (
    <>
      <DialogHeader>
        <DialogTitle>{copy.bots.branch.title}</DialogTitle>
        <DialogDescription>{copy.bots.branch.body}</DialogDescription>
      </DialogHeader>
      {failed ? (
        <p role="alert" className="text-sm text-destructive">
          {copy.bots.branch.failed}
        </p>
      ) : null}
      <DialogFooter>
        <Button variant="outline" onClick={() => onOpenChange(false)}>
          {copy.bots.branch.cancel}
        </Button>
        <Button onClick={onConfirm} disabled={busy}>
          {copy.bots.branch.confirm}
        </Button>
      </DialogFooter>
    </>
  );
}
