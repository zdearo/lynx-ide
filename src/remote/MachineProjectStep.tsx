import { useEffect, useState } from "react";
import { commands } from "@/bindings";
import { SegmentedControl } from "@/components/SegmentedControl";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { errorMessage } from "@/lib/error-message";
import { HostFolderBrowser } from "@/remote/HostFolderBrowser";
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
  const [picked, setPicked] = useState<string>();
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
        <HostFolderBrowser
          alias={alias}
          pick="repository"
          value={picked}
          onChange={setPicked}
        />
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
