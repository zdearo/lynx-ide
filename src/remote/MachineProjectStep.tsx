import { useEffect, useState } from "react";
import {
  ArrowUpIcon,
  CaretRightIcon,
  CheckCircleIcon,
  FolderIcon,
  GitBranchIcon,
} from "@phosphor-icons/react";

import { commands, type HostFolders } from "@/bindings";
import { SegmentedControl } from "@/components/SegmentedControl";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { unwrapRemote } from "@/remote/remote-result";
import { machineCopy as copy } from "@/ui-copy/machines";
import { useWorkspaceStore } from "@/workspace/workspace-store";

type Source = "folder" | "clone";

/** The last step: keep the machine, with a repository of it or a clone. */
export function MachineProjectStep({
  alias,
  onDone,
}: {
  alias: string;
  onDone: () => void;
}) {
  const [source, setSource] = useState<Source>("folder");
  const [folders, setFolders] = useState<HostFolders>();
  const [picked, setPicked] = useState<string>();
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const [path, setPath] = useState("");
  const repoId = useWorkspaceStore(
    (state) =>
      state.repos.find((repo) =>
        state.worktrees[repo.id]?.some(
          (worktree) => worktree.path === state.selectedWorktreePath,
        ),
      )?.id,
  );

  useEffect(() => {
    let current = true;
    unwrapRemote(commands.remoteHostFolders(alias, path)).then(
      (next) => {
        if (!current) return;
        setFolders(next);
        setPicked(next.git ? next.path : undefined);
        setError(undefined);
      },
      (failure: unknown) => current && setError(errorMessage(failure)),
    );
    return () => {
      current = false;
    };
  }, [alias, path]);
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

  const chosen =
    source === "folder"
      ? picked && { path: picked }
      : url.trim()
        ? { url: url.trim() }
        : undefined;
  const inside = (name: string) =>
    `${folders?.path.replace(/\/$/, "")}/${name}`;
  // Repositories first: they are what is being looked for.
  const listed = [...(folders?.folders ?? [])].sort(
    (a, b) => Number(b.git) - Number(a.git),
  );

  return (
    <form
      className="flex min-h-0 flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (chosen && !busy) void finish(chosen);
      }}
    >
      <SegmentedControl
        fill
        label={copy.project}
        options={[
          { value: "folder", label: copy.folder },
          { value: "clone", label: copy.cloneRepository },
        ]}
        value={source}
        onChange={setSource}
      />
      {source === "folder" ? (
        <>
          <div className="flex items-center gap-2">
            <TooltipIconButton
              label={copy.openParent}
              size="icon-sm"
              disabled={!folders || folders.path === "/"}
              onClick={() =>
                setPath(folders!.path.replace(/\/[^/]+$/, "") || "/")
              }
            >
              <ArrowUpIcon aria-hidden="true" />
            </TooltipIconButton>
            <span
              className="truncate font-mono text-nested text-muted-foreground"
              title={folders?.path}
            >
              {folders?.path ?? copy.checking}
            </span>
          </div>
          <ul
            aria-label={copy.folder}
            className="grid max-h-56 min-h-24 content-start gap-0.5 overflow-y-auto rounded-md bg-muted/40 p-1"
          >
            {folders?.git && (
              <Row
                name={copy.thisFolder}
                git
                selected={picked === folders.path}
                onClick={() => setPicked(folders.path)}
              />
            )}
            {listed.map((folder) => (
              <Row
                key={folder.name}
                name={folder.name}
                git={folder.git}
                selected={picked === inside(folder.name)}
                onClick={() =>
                  folder.git
                    ? setPicked(inside(folder.name))
                    : setPath(inside(folder.name))
                }
              />
            ))}
            {folders && !folders.git && listed.length === 0 && (
              <li className="px-2 py-1 text-meta text-muted-foreground">
                {copy.noFolders}
              </li>
            )}
          </ul>
        </>
      ) : (
        <div className="grid gap-2">
          <Input
            aria-label={copy.cloneUrl}
            placeholder={copy.cloneUrl}
            autoFocus
            spellCheck={false}
            value={url}
            onChange={(event) => setUrl(event.target.value)}
          />
          <p className="text-meta text-muted-foreground">{copy.cloneHint}</p>
        </div>
      )}
      {error && (
        <p role="alert" className="text-meta break-words text-destructive">
          {error}
        </p>
      )}
      <div className="flex justify-between gap-2">
        <Button
          type="button"
          variant="ghost"
          disabled={busy}
          onClick={() => void finish()}
        >
          {copy.skipProject}
        </Button>
        <Button type="submit" disabled={!chosen || busy}>
          {source === "folder" ? copy.addProject : copy.clone}
        </Button>
      </div>
    </form>
  );
}

/** A repository is picked; any other folder is opened. */
function Row({
  name,
  git,
  selected,
  onClick,
}: {
  name: string;
  git: boolean;
  selected: boolean;
  onClick: () => void;
}) {
  const Icon = git ? GitBranchIcon : FolderIcon;
  return (
    <li className="min-w-0">
      <Button
        type="button"
        variant="ghost"
        size="sm"
        aria-pressed={git ? selected : undefined}
        className={cn(
          "w-full justify-start gap-2 font-normal",
          selected && "bg-muted",
        )}
        onClick={onClick}
      >
        <Icon
          aria-label={git ? copy.gitFolder : undefined}
          aria-hidden={git ? undefined : true}
        />
        <span className="min-w-0 flex-1 truncate text-left">{name}</span>
        {selected ? (
          <CheckCircleIcon aria-hidden="true" weight="fill" />
        ) : (
          !git && (
            <CaretRightIcon
              aria-hidden="true"
              className="text-muted-foreground"
            />
          )
        )}
      </Button>
    </li>
  );
}
