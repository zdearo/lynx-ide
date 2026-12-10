import { useEffect, useMemo, useState, type FormEvent } from "react";

import { commands, type RepoRefs } from "@/bindings";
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
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";
import { remoteProjectCopy as remoteCopy } from "@/ui-copy/remote-project";
import { LOCAL_DESTINATION, RemoteHostPicker } from "@/remote/RemoteHostPicker";
import { useRemoteStore } from "@/remote/remote-ipc";
import { isSshProjectId } from "@/remote/worktree-key";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { BaseRefPicker } from "@/workspace/worktrees/BaseRefPicker";
import { baseRefOptions } from "@/workspace/worktrees/base-ref-search";
import {
  useWorkspaceStore,
  type WorktreeDraft,
} from "@/workspace/workspace-store";

export function NewWorktreeDialog() {
  const draft = useWorkspaceStore((state) => state.draft);
  const closeNewWorktree = useWorkspaceStore((state) => state.closeNewWorktree);

  return (
    <Dialog
      open={draft !== null}
      onOpenChange={(open) => {
        if (!open) closeNewWorktree();
      }}
    >
      {/* Mounted only while a draft exists, so reopening after an error starts from what was typed. */}
      {draft && <NewWorktreeForm draft={draft} />}
    </Dialog>
  );
}

function NewWorktreeForm({ draft }: { draft: WorktreeDraft }) {
  const createWorktree = useWorkspaceStore((state) => state.createWorktree);
  const closeNewWorktree = useWorkspaceStore((state) => state.closeNewWorktree);

  const hosts = useRemoteStore((state) => state.hosts);
  const [destination, setDestination] = useState(LOCAL_DESTINATION);
  const imported = isSshProjectId(draft.repoId);
  const remoteDestination = !imported && destination !== LOCAL_DESTINATION;
  const [name, setName] = useState(draft.name);
  const [baseRef, setBaseRef] = useState<string | null>(draft.baseRef);
  const [error, setError] = useState<string | null>(draft.error);
  const [refs, setRefs] = useState<RepoRefs | null>(null);
  const options = useMemo(() => (refs ? baseRefOptions(refs) : null), [refs]);

  useEffect(() => {
    void useRemoteStore.getState().load();
  }, []);

  useEffect(() => {
    let cancelled = false;
    unwrap(commands.repoRefs(draft.repoId))
      .then((loaded) => {
        if (!cancelled) setRefs(loaded);
      })
      // Without the list the backend still picks the default base.
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [draft.repoId]);

  const base = baseRef ?? refs?.defaultBase ?? "";
  const canSubmit =
    name.trim().length > 0 &&
    (!remoteDestination ||
      (base.length > 0 && hosts.some((host) => host.id === destination)));

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!canSubmit) return;
    if (remoteDestination) {
      const local = useWorkspaceStore.getState();
      if (local.collapsedRepoIds[draft.repoId]) local.toggleRepo(draft.repoId);
      closeNewWorktree();
      useRemoteProjectState.getState().start({
        kind: "worktree",
        hostId: destination,
        repoId: draft.repoId,
        name: name.trim(),
        base,
      });
      return;
    }
    void createWorktree({ repoId: draft.repoId, name, baseRef, error: null });
  }

  return (
    <DialogContent className="sm:max-w-md">
      <form onSubmit={submit} className="grid gap-4">
        <DialogHeader>
          <DialogTitle>{copy.newWorktree.title}</DialogTitle>
          <DialogDescription>
            {remoteDestination
              ? remoteCopy.worktreeDescription
              : copy.newWorktree.description}
          </DialogDescription>
        </DialogHeader>

        <div className="grid gap-1.5">
          <Label htmlFor="worktree-name">{copy.newWorktree.nameLabel}</Label>
          <Input
            id="worktree-name"
            value={name}
            autoComplete="off"
            spellCheck={false}
            placeholder={copy.newWorktree.namePlaceholder}
            aria-invalid={error !== null}
            aria-describedby="worktree-name-hint"
            onChange={(event) => {
              setName(event.target.value);
              setError(null);
            }}
          />
          {error ? (
            <p
              id="worktree-name-hint"
              role="alert"
              className="text-xs text-destructive"
            >
              {error}
            </p>
          ) : (
            <p
              id="worktree-name-hint"
              className="text-xs text-muted-foreground"
            >
              {copy.newWorktree.nameHint}
            </p>
          )}
        </div>

        {!imported && (hosts.length > 0 || remoteDestination) && (
          <div className="grid gap-1.5">
            <Label htmlFor="worktree-destination">{remoteCopy.where}</Label>
            <RemoteHostPicker
              id="worktree-destination"
              hosts={hosts}
              value={destination}
              onChange={setDestination}
              allowLocal
            />
          </div>
        )}
        <div className="grid gap-1.5">
          <Label htmlFor="worktree-base">{copy.newWorktree.baseLabel}</Label>
          <BaseRefPicker
            id="worktree-base"
            value={base}
            options={options}
            onChange={setBaseRef}
          />
          {remoteDestination && (
            <p className="text-meta text-muted-foreground">
              {remoteCopy.baseHint}
            </p>
          )}
        </div>

        <DialogFooter>
          <Button type="button" variant="ghost" onClick={closeNewWorktree}>
            {copy.newWorktree.cancel}
          </Button>
          <Button type="submit" disabled={!canSubmit}>
            {copy.newWorktree.create}
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  );
}
