import { useEffect, useId, useState, type FormEvent } from "react";
import { FolderIcon, GitBranchIcon, PlusIcon } from "@phosphor-icons/react";

import {
  commands,
  type HostFolders,
  type MachineCheck,
  type SshAliasDraft,
} from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { errorMessage } from "@/lib/error-message";
import { MachineAccounts } from "@/remote/MachineAccounts";
import { MachineChecks } from "@/remote/MachineChecks";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { unwrapRemote } from "@/remote/remote-result";
import { machineCopy as copy } from "@/ui-copy/machines";
import { useWorkspaceStore } from "@/workspace/workspace-store";

export function AddMachineDialog({ compact = false }: { compact?: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        {compact ? (
          <TooltipIconButton label={copy.add} size="icon-sm">
            <PlusIcon aria-hidden="true" />
          </TooltipIconButton>
        ) : (
          <Button variant="outline" size="sm">
            <PlusIcon aria-hidden="true" />
            {copy.add}
          </Button>
        )}
      </DialogTrigger>
      <DialogContent className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>{copy.add}</DialogTitle>
        </DialogHeader>
        {open && <AddMachine onDone={() => setOpen(false)} />}
      </DialogContent>
    </Dialog>
  );
}

function AddMachine({ onDone }: { onDone: () => void }) {
  const listId = useId();
  const [target, setTarget] = useState("");
  const [known, setKnown] = useState<string[]>([]);
  const [draft, setDraft] = useState<SshAliasDraft>();
  const [alias, setAlias] = useState<string>();
  const [check, setCheck] = useState<MachineCheck>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    let current = true;
    unwrapRemote(commands.remoteSshHosts()).then(
      (hosts) => current && setKnown(hosts),
      () => {},
    );
    return () => {
      current = false;
    };
  }, []);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const value = target.trim();
    if (!value) return;
    setError(undefined);
    try {
      if (draft) {
        const added = await unwrapRemote(commands.remoteSshAliasAdd(value));
        setDraft(undefined);
        setAlias(added);
      } else if (value.includes("@")) {
        setDraft(await unwrapRemote(commands.remoteSshAliasDraft(value)));
      } else {
        setAlias(value);
      }
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }

  const ready = check?.ssh === "ready" && check.tools?.git === "ready";

  return (
    <div className="grid gap-4">
      <form className="grid gap-2" onSubmit={(event) => void submit(event)}>
        <div className="flex gap-2">
          <Input
            aria-label={copy.host}
            aria-describedby={`${listId}-hint`}
            list={listId}
            spellCheck={false}
            autoCapitalize="none"
            autoComplete="off"
            maxLength={320}
            placeholder={copy.hostPlaceholder}
            value={target}
            onChange={(event) => {
              setTarget(event.target.value);
              setDraft(undefined);
              setAlias(undefined);
              setCheck(undefined);
            }}
          />
          <Button type="submit" disabled={!target.trim()}>
            {draft ? copy.writeAndCheck : copy.check}
          </Button>
        </div>
        <datalist id={listId}>
          {known.map((host) => (
            <option key={host} value={host} />
          ))}
        </datalist>
        <p id={`${listId}-hint`} className="text-meta text-muted-foreground">
          {copy.hostHint}
        </p>
        {draft && (
          <div className="grid gap-1">
            <p className="text-meta text-muted-foreground">{copy.willWrite}</p>
            <pre className="overflow-x-auto rounded-md bg-muted px-3 py-2 font-mono text-nested">
              {draft.block}
            </pre>
          </div>
        )}
        {error && (
          <p role="alert" className="text-meta break-words text-destructive">
            {error}
          </p>
        )}
      </form>
      {alias && <MachineChecks key={alias} alias={alias} onCheck={setCheck} />}
      {alias && check?.ssh === "ready" && (
        <MachineAccounts key={`accounts:${alias}`} alias={alias} />
      )}
      {alias && ready && (
        <MachineProject
          key={`project:${alias}`}
          alias={alias}
          onDone={onDone}
        />
      )}
    </div>
  );
}

/** The last step: keep the machine, with a folder of it or a clone. */
function MachineProject({
  alias,
  onDone,
}: {
  alias: string;
  onDone: () => void;
}) {
  const [folders, setFolders] = useState<HostFolders>();
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const repoId = useWorkspaceStore(
    (state) =>
      state.repos.find((repo) =>
        state.worktrees[repo.id]?.some(
          (worktree) => worktree.path === state.selectedWorktreePath,
        ),
      )?.id,
  );

  const list = (path: string) =>
    unwrapRemote(commands.remoteHostFolders(alias, path)).then(
      (next) => {
        setFolders(next);
        setError(undefined);
      },
      (failure: unknown) => setError(errorMessage(failure)),
    );

  useEffect(() => {
    let current = true;
    unwrapRemote(commands.remoteHostFolders(alias, "")).then(
      (next) => current && setFolders(next),
      (failure: unknown) => current && setError(errorMessage(failure)),
    );
    return () => {
      current = false;
    };
  }, [alias]);
  useEffect(() => {
    if (!repoId) return;
    let current = true;
    // The open project's own URL, so it can be cloned there; nothing else of it travels.
    unwrapRemote(commands.remoteRepoOrigin(repoId)).then(
      (origin) => current && origin && setUrl(origin),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [repoId]);

  async function finish(project?: { path: string } | { url: string }) {
    setBusy(true);
    setError(undefined);
    try {
      const remote = useRemoteStore.getState();
      const host =
        remote.hosts.find((entry) => entry.alias === alias) ??
        (await remote.addHost(alias, alias, true));
      remote.selectHost(host.id);
      if (project) {
        const scopeId = useWorkspaceStore.getState().activeWorkspaceId;
        useRemoteProjectState
          .getState()
          .start(
            "path" in project
              ? { kind: "import", hostId: host.id, path: project.path, scopeId }
              : { kind: "clone", hostId: host.id, url: project.url, scopeId },
          );
      }
      onDone();
    } catch (failure) {
      setError(errorMessage(failure));
      setBusy(false);
    }
  }

  const parent = folders?.path.replace(/\/[^/]+$/, "") || "/";

  return (
    <fieldset className="grid min-w-0 gap-2" disabled={busy}>
      <legend className="text-ui font-medium">{copy.project}</legend>
      <p className="text-meta text-muted-foreground">{copy.projectHint}</p>
      {folders && (
        <>
          <p className="truncate font-mono text-nested" title={folders.path}>
            {folders.path}
          </p>
          <ul
            aria-label={copy.folder}
            className="max-h-48 overflow-y-auto rounded-md bg-muted/40 p-1"
          >
            {folders.path !== "/" && (
              <li>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="w-full justify-start font-normal"
                  onClick={() => void list(parent)}
                >
                  ..<span className="sr-only">{copy.openParent}</span>
                </Button>
              </li>
            )}
            {folders.folders.map((folder) => (
              <li key={folder.name}>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="w-full justify-start font-normal"
                  onClick={() =>
                    void list(
                      `${folders.path.replace(/\/$/, "")}/${folder.name}`,
                    )
                  }
                >
                  {folder.git ? (
                    <GitBranchIcon aria-label={copy.gitFolder} />
                  ) : (
                    <FolderIcon aria-hidden="true" />
                  )}
                  <span className="truncate">{folder.name}</span>
                </Button>
              </li>
            ))}
          </ul>
          <Button
            type="button"
            size="sm"
            className="justify-self-start"
            disabled={!folders.git}
            onClick={() => void finish({ path: folders.path })}
          >
            {copy.useFolder}
          </Button>
        </>
      )}
      <form
        className="flex gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (url.trim()) void finish({ url: url.trim() });
        }}
      >
        <Input
          aria-label={copy.cloneUrl}
          placeholder={copy.cloneUrl}
          spellCheck={false}
          value={url}
          onChange={(event) => setUrl(event.target.value)}
        />
        <Button type="submit" variant="outline" disabled={!url.trim()}>
          {copy.clone}
        </Button>
      </form>
      <p className="text-meta text-muted-foreground">{copy.cloneHint}</p>
      {error && (
        <p role="alert" className="text-meta break-words text-destructive">
          {error}
        </p>
      )}
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="justify-self-end"
        onClick={() => void finish()}
      >
        {copy.skipProject}
      </Button>
    </fieldset>
  );
}
