import { useMemo, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { useDialogStore, type MoveTarget } from "@/dialog-store";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";
import { isMirrored } from "@/workspace/projects/linked-folders";
import { projectScopes } from "@/workspace/projects/project-scopes";
import { useWorkspaceStore } from "@/workspace/workspace-store";

export function MoveDialog() {
  const target = useDialogStore((state) => state.moveTarget);
  const askMove = useDialogStore((state) => state.askMove);
  return (
    <Dialog
      open={target !== null}
      onOpenChange={(open) => {
        if (!open) askMove(null);
      }}
    >
      {target && (
        <MoveForm
          key={target.kind === "repo" ? target.repo.id : target.folder.id}
          target={target}
          onDone={() => askMove(null)}
        />
      )}
    </Dialog>
  );
}

function MoveForm({
  target,
  onDone,
}: {
  target: MoveTarget;
  onDone: () => void;
}) {
  const folders = useWorkspaceStore((state) => state.folders);
  const repos = useWorkspaceStore((state) => state.repos);
  const scopes = useMemo(() => projectScopes(folders, repos), [folders, repos]);
  const currentParent =
    target.kind === "repo" ? target.repo.folderId : target.folder.parentId;
  const currentWorkspace =
    target.kind === "repo"
      ? (scopes.byRepo.get(target.repo.id) ?? "")
      : (target.folder.parentId ?? "");
  const [workspace, setWorkspace] = useState(currentWorkspace);
  const scope = scopes.byId.get(workspace || null);
  const groups =
    scope?.nodes.flatMap((node) =>
      node.kind === "folder" && !isMirrored(node.folder) ? [node.folder] : [],
    ) ?? [];
  const [group, setGroup] = useState(
    target.kind === "repo" && currentParent !== currentWorkspace
      ? (currentParent ?? "")
      : "",
  );
  const sourceOnly =
    group !== "" && !groups.some(({ id }) => id === group)
      ? folders.find(({ id }) => id === group)
      : undefined;
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const destination =
    (target.kind === "repo" ? group || workspace : workspace) || null;
  const name = target.kind === "repo" ? target.repo.name : target.folder.name;
  const valid =
    scope !== undefined &&
    (target.kind === "repo" || Boolean(workspace)) &&
    (!group || groups.some(({ id }) => id === group));
  const unchanged = destination === currentParent;

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (unchanged || !valid || busy) return;
    setBusy(true);
    setError(null);
    try {
      const state = useWorkspaceStore.getState();
      if (target.kind === "repo")
        await state.moveRepo(target.repo.id, destination);
      else await state.moveFolder(target.folder.id, destination);
      onDone();
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setBusy(false);
    }
  }

  const selectStyle =
    "h-8 w-full rounded-md border border-input bg-background px-2 text-ui";
  return (
    <DialogContent className="sm:max-w-md">
      <form onSubmit={submit} className="grid gap-4">
        <DialogHeader>
          <DialogTitle>{copy.move.title(name)}</DialogTitle>
          <DialogDescription>{copy.move.description}</DialogDescription>
        </DialogHeader>
        <div className="grid gap-1.5">
          <Label htmlFor="move-workspace">{copy.workspaces.destination}</Label>
          <select
            id="move-workspace"
            className={selectStyle}
            value={workspace}
            onChange={(event) => {
              setWorkspace(event.target.value);
              setGroup("");
            }}
          >
            {scopes.scopes.map(
              ({ workspace }) =>
                workspace && (
                  <option key={workspace.id} value={workspace.id}>
                    {workspace.name}
                  </option>
                ),
            )}
            {target.kind === "repo" && (
              <option value="">{copy.workspaces.unassigned}</option>
            )}
          </select>
        </div>
        {target.kind === "repo" &&
          workspace &&
          (groups.length > 0 || sourceOnly) && (
            <div className="grid gap-1.5">
              <Label htmlFor="move-group">{copy.workspaces.group}</Label>
              <select
                id="move-group"
                className={selectStyle}
                value={group}
                onChange={(event) => setGroup(event.target.value)}
              >
                <option value="">{copy.workspaces.ungrouped}</option>
                {sourceOnly && (
                  <option value={sourceOnly.id} disabled>
                    {sourceOnly.name}
                  </option>
                )}
                {groups.map(({ id, name }) => (
                  <option key={id} value={id}>
                    {name}
                  </option>
                ))}
              </select>
            </div>
          )}
        {error && (
          <p role="alert" className="text-meta text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <Button type="button" variant="ghost" onClick={onDone}>
            {copy.folders.cancel}
          </Button>
          <Button type="submit" disabled={unchanged || !valid || busy}>
            {copy.move.confirm}
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  );
}
