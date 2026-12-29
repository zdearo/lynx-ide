import { useEffect, useId, useState, type FormEvent } from "react";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import {
  FolderOpenIcon,
  FolderPlusIcon,
  PlugsConnectedIcon,
} from "@phosphor-icons/react";
import type { IconComponent } from "@/components/icons/icon-component";

import { SegmentedControl } from "@/components/SegmentedControl";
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
import { useDialogStore } from "@/dialog-store";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";
import { RemoteHostPicker } from "@/remote/RemoteHostPicker";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { remoteCopy } from "@/ui-copy/remote";
import { remoteProjectCopy as remote } from "@/ui-copy/remote-project";
import { openRepositoryFromPicker } from "@/workspace/projects/open-repository";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** Adds a project: a repository already on disk, or a new empty one. */
export function AddProjectDialog() {
  const isOpen = useDialogStore((state) => state.addProjectOpen);
  const target = useDialogStore((state) => state.addProjectDestination);
  const activeId = useWorkspaceStore((state) => state.activeWorkspaceId);
  const askAddProject = useDialogStore((state) => state.askAddProject);

  return (
    <Dialog open={isOpen} onOpenChange={askAddProject}>
      {isOpen && (
        <AddProjectSteps
          destination={target === undefined ? activeId : target}
          onClose={() => askAddProject(false)}
        />
      )}
    </Dialog>
  );
}

/** The chooser first; "Create new project" swaps in the form. Remounts on each open. */
function AddProjectSteps({
  onClose,
  destination,
}: {
  onClose: () => void;
  destination: string | null;
}) {
  const [mode, setMode] = useState<"choose" | "create" | "import" | "clone">(
    "choose",
  );
  const activeScope = useWorkspaceStore((state) => state.activeWorkspaceId);
  const folder = useWorkspaceStore((state) =>
    state.folders.find(({ id }) => id === destination),
  );
  const destinationName = folder?.name ?? copy.workspaces.unassigned;
  const askFolderDialog = useDialogStore((state) => state.askFolderDialog);
  // Groups are one level deep: only a workspace can take one.
  const newGroup =
    folder && folder.parentId === null
      ? () => {
          onClose();
          askFolderDialog({ mode: "create", parentId: folder.id });
        }
      : undefined;

  return (
    <DialogContent className="sm:max-w-md">
      {mode === "create" ? (
        <CreateProjectForm
          destination={destination}
          destinationName={destinationName}
          onBack={() => setMode("choose")}
          onDone={onClose}
        />
      ) : mode === "import" || mode === "clone" ? (
        <RemoteProjectForm
          mode={mode}
          onModeChange={setMode}
          scopeId={activeScope}
          onBack={() => setMode("choose")}
          onDone={onClose}
        />
      ) : (
        <ProjectChooser
          destinationName={destinationName}
          onBrowse={() => {
            onClose();
            void openRepositoryFromPicker(destination);
          }}
          onCreate={() => setMode("create")}
          onRemote={() => setMode("import")}
          onNewGroup={newGroup}
        />
      )}
    </DialogContent>
  );
}

function ProjectChooser({
  onBrowse,
  onCreate,
  onRemote,
  onNewGroup,
  destinationName,
}: {
  destinationName: string;
  onBrowse: () => void;
  onCreate: () => void;
  onRemote: () => void;
  onNewGroup?: () => void;
}) {
  return (
    <>
      <DialogHeader>
        <DialogTitle>{copy.addProject.title}</DialogTitle>
        <DialogDescription>
          {copy.workspaces.addLocation(destinationName)}
        </DialogDescription>
      </DialogHeader>
      <div className="grid grid-cols-2 gap-2">
        <ProjectOption
          icon={FolderOpenIcon}
          title={copy.addProject.browse}
          description={copy.addProject.browseDescription}
          onSelect={onBrowse}
        />
        <ProjectOption
          icon={FolderPlusIcon}
          title={copy.addProject.create}
          description={copy.addProject.createDescription}
          onSelect={onCreate}
        />
      </div>
      <div className="flex flex-wrap justify-between gap-2">
        <Button variant="ghost" onClick={onRemote}>
          <PlugsConnectedIcon aria-hidden />
          {copy.addProject.remote}
        </Button>
        {onNewGroup && (
          <Button variant="ghost" onClick={onNewGroup}>
            {copy.folders.newFolder}
          </Button>
        )}
      </div>
    </>
  );
}

function ProjectOption({
  icon: Icon,
  title,
  description,
  onSelect,
}: {
  icon: IconComponent;
  title: string;
  description: string;
  onSelect: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onSelect}
      className="grid content-start gap-2 rounded-lg bg-muted/40 p-3 text-left transition-colors hover:bg-muted focus-visible:ring-[3px] focus-visible:ring-ring/50 focus-visible:outline-none"
    >
      <Icon aria-hidden className="size-4 text-muted-foreground" />
      <span className="grid min-w-0 gap-0.5">
        <span className="text-ui font-medium text-foreground">{title}</span>
        <span className="text-nested text-muted-foreground">{description}</span>
      </span>
    </button>
  );
}

function CreateProjectForm({
  onBack,
  onDone,
  destination,
  destinationName,
}: {
  destination: string | null;
  destinationName: string;
  onBack: () => void;
  onDone: () => void;
}) {
  const createProject = useWorkspaceStore((state) => state.createProject);
  const [name, setName] = useState("");
  const [location, setLocation] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const canSubmit = name.trim().length > 0 && location !== null && !busy;

  async function chooseLocation() {
    try {
      const chosen = await pickFolder({ directory: true, multiple: false });
      if (typeof chosen === "string") setLocation(chosen);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!canSubmit || location === null) return;
    setBusy(true);
    setError(null);
    try {
      await createProject(location, name, destination);
      onDone();
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form onSubmit={submit} className="grid gap-4">
      <DialogHeader>
        <DialogTitle>{copy.addProject.create}</DialogTitle>
        <DialogDescription>{copy.addProject.createSummary}</DialogDescription>
        <p className="text-meta text-muted-foreground">
          {copy.workspaces.addLocation(destinationName)}
        </p>
      </DialogHeader>

      <div className="grid gap-1.5">
        <Label htmlFor="project-name">{copy.addProject.nameLabel}</Label>
        <Input
          id="project-name"
          value={name}
          autoComplete="off"
          placeholder={copy.addProject.namePlaceholder}
          aria-invalid={error !== null}
          onChange={(event) => {
            setName(event.target.value);
            setError(null);
          }}
        />
      </div>

      <div className="grid gap-1.5">
        <Label>{copy.addProject.locationLabel}</Label>
        <div className="flex items-center gap-3">
          <p
            id="project-location"
            className={cn(
              "min-w-0 flex-1 text-ui break-all",
              location ? "text-foreground" : "text-muted-foreground",
            )}
          >
            {location ?? copy.addProject.noLocation}
          </p>
          <Button
            type="button"
            variant="outline"
            aria-describedby="project-location"
            onClick={() => void chooseLocation()}
          >
            {copy.addProject.chooseLocation}
          </Button>
        </div>
        <p className="text-meta text-muted-foreground">
          {copy.addProject.locationHint}
        </p>
      </div>

      {error && (
        <p role="alert" className="text-meta text-destructive">
          {error}
        </p>
      )}

      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onBack}>
          {copy.addProject.back}
        </Button>
        <Button type="submit" disabled={!canSubmit}>
          {copy.addProject.submit}
        </Button>
      </DialogFooter>
    </form>
  );
}

function RemoteProjectForm({
  mode,
  onModeChange,
  scopeId,
  onBack,
  onDone,
}: {
  mode: "import" | "clone";
  onModeChange: (mode: "import" | "clone") => void;
  scopeId: string | null;
  onBack: () => void;
  onDone: () => void;
}) {
  const id = useId();
  const hosts = useRemoteStore((s) => s.hosts);
  const ready = useRemoteStore((s) => s.hostList?.phase === "ready");
  const loadError = useRemoteStore((s) =>
    s.hostList?.phase === "error" ? s.hostList.error : undefined,
  );
  const [hostId, setHost] = useState("");
  const [input, setInput] = useState("");
  const target = hostId || hosts[0]?.id || "";
  const available = hosts.some((host) => host.id === target);
  const submit = mode === "import" ? remote.import : remote.clone;
  useEffect(() => {
    void useRemoteStore.getState().load();
  }, []);

  return (
    <form
      className="grid gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        if (!input.trim() || !available) return;
        useRemoteProjectState
          .getState()
          .start(
            mode === "import"
              ? { kind: "import", hostId: target, path: input.trim(), scopeId }
              : { kind: "clone", hostId: target, url: input.trim(), scopeId },
          );
        onDone();
      }}
    >
      <DialogHeader>
        <DialogTitle>{submit}</DialogTitle>
        <DialogDescription>
          {mode === "import" ? remote.importHint : remote.cloneHint}
        </DialogDescription>
      </DialogHeader>
      <SegmentedControl
        label={copy.addProject.remote}
        options={[
          { value: "import", label: copy.addProject.remoteExisting },
          { value: "clone", label: copy.addProject.remoteClone },
        ]}
        value={mode}
        onChange={onModeChange}
      />
      <div className="grid gap-1.5">
        <Label htmlFor={`${id}-host`}>{remote.remoteHost}</Label>
        <RemoteHostPicker
          id={`${id}-host`}
          hosts={hosts}
          value={target}
          onChange={setHost}
        />
        {ready && hosts.length === 0 && (
          <p className="text-meta text-muted-foreground">{remote.noHosts}</p>
        )}
        {loadError && (
          <div className="flex flex-wrap items-center gap-2">
            <p role="alert" className="text-meta text-destructive">
              {loadError}
            </p>
            <Button
              size="xs"
              variant="outline"
              type="button"
              onClick={() => void useRemoteStore.getState().load()}
            >
              {remoteCopy.retry}
            </Button>
          </div>
        )}
      </div>
      <div className="grid gap-1.5">
        <Label htmlFor={`${id}-input`}>
          {mode === "import" ? remoteCopy.path : remote.repositoryUrl}
        </Label>
        <Input
          id={`${id}-input`}
          value={input}
          required
          autoCapitalize="none"
          spellCheck={false}
          onChange={(event) => setInput(event.target.value)}
          placeholder={
            mode === "import"
              ? remoteCopy.pathPlaceholder
              : remote.urlPlaceholder
          }
        />
      </div>
      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onBack}>
          {remote.back}
        </Button>
        <Button type="submit" disabled={!available || !input.trim()}>
          {submit}
        </Button>
      </DialogFooter>
    </form>
  );
}
