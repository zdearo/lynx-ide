import { useEffect, useId, useState, type FormEvent } from "react";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import {
  DownloadSimpleIcon,
  FolderOpenIcon,
  FolderPlusIcon,
} from "@phosphor-icons/react";
import type { IconComponent } from "@/components/icons/icon-component";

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
import { AddMachineDialog } from "@/remote/AddMachineDialog";
import { HostFolderBrowser } from "@/remote/HostFolderBrowser";
import { LOCAL_DESTINATION, RemoteHostPicker } from "@/remote/RemoteHostPicker";
import type { Host } from "@/remote/remote-contract";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { openRepositoryFromPicker } from "@/workspace/projects/open-repository";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** Adds a project, on this computer or on a machine, the same way. */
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

type Action = "open" | "clone" | "create";

/** The chooser first, then the form of what was picked. Remounts on each open. */
function AddProjectSteps({
  onClose,
  destination,
}: {
  onClose: () => void;
  destination: string | null;
}) {
  const [action, setAction] = useState<Action>();
  const [machine, setMachine] = useState(LOCAL_DESTINATION);
  const hosts = useRemoteStore((state) => state.hosts);
  const hostsRead = useRemoteStore(
    (state) => state.hostList?.phase === "ready",
  );
  const host = hosts.find((entry) => entry.id === machine);
  // A machine takes a workspace, not a group.
  const activeScope = useWorkspaceStore((state) => state.activeWorkspaceId);
  const folder = useWorkspaceStore((state) =>
    state.folders.find(({ id }) => id === (host ? activeScope : destination)),
  );
  const destinationName = folder?.name ?? copy.workspaces.unassigned;
  const askFolderDialog = useDialogStore((state) => state.askFolderDialog);
  const machineId = useId();
  // Groups are one level deep: only a workspace can take one.
  const newGroup =
    folder && folder.parentId === null
      ? () => {
          onClose();
          askFolderDialog({ mode: "create", parentId: folder.id });
        }
      : undefined;

  useEffect(() => {
    void useRemoteStore.getState().load();
  }, []);

  function choose(next: Action) {
    // This computer has its own folder picker.
    if (next === "open" && !host) {
      onClose();
      void openRepositoryFromPicker(destination);
      return;
    }
    setAction(next);
  }

  return (
    <DialogContent className="sm:max-w-md">
      {action ? (
        <ProjectForm
          action={action}
          host={host}
          destination={destination}
          scopeId={activeScope}
          destinationName={destinationName}
          onBack={() => setAction(undefined)}
          onDone={onClose}
        />
      ) : (
        <>
          <DialogHeader>
            <DialogTitle>{copy.addProject.title}</DialogTitle>
            <DialogDescription>
              {copy.workspaces.addLocation(destinationName)}
            </DialogDescription>
          </DialogHeader>
          {hosts.length > 0 && (
            <div className="grid gap-1.5">
              <Label htmlFor={machineId}>{copy.addProject.machine}</Label>
              <RemoteHostPicker
                id={machineId}
                hosts={hosts}
                value={machine}
                onChange={setMachine}
                allowLocal
              />
            </div>
          )}
          <div className="grid grid-cols-3 gap-2">
            <ProjectOption
              icon={FolderOpenIcon}
              title={copy.addProject.open}
              description={copy.addProject.openDescription}
              onSelect={() => choose("open")}
            />
            <ProjectOption
              icon={DownloadSimpleIcon}
              title={copy.addProject.clone}
              description={copy.addProject.cloneDescription}
              onSelect={() => choose("clone")}
            />
            <ProjectOption
              icon={FolderPlusIcon}
              title={copy.addProject.create}
              description={copy.addProject.createDescription}
              onSelect={() => choose("create")}
            />
          </div>
          <div className="flex flex-wrap justify-between gap-2 empty:hidden">
            {hostsRead && hosts.length === 0 && <AddMachineDialog />}
            {newGroup && (
              <Button variant="ghost" className="ml-auto" onClick={newGroup}>
                {copy.folders.newFolder}
              </Button>
            )}
          </div>
        </>
      )}
    </DialogContent>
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

/** One form for the three actions; only how a folder is chosen depends on the machine. */
function ProjectForm({
  action,
  host,
  destination,
  scopeId,
  destinationName,
  onBack,
  onDone,
}: {
  action: Action;
  host: Host | undefined;
  destination: string | null;
  scopeId: string | null;
  destinationName: string;
  onBack: () => void;
  onDone: () => void;
}) {
  const id = useId();
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [location, setLocation] = useState<string>();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // A machine keeps its clones in a folder of Lynx: there is nothing to choose.
  const needsLocation = !(host && action === "clone");
  const canSubmit =
    !busy &&
    (action !== "create" || name.trim().length > 0) &&
    (action !== "clone" || url.trim().length > 0) &&
    (!needsLocation || location !== undefined);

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
    if (!canSubmit) return;
    if (host) {
      const hostId = host.id;
      useRemoteProjectState.getState().start(
        action === "clone"
          ? { kind: "clone", hostId, url: url.trim(), scopeId }
          : action === "open"
            ? { kind: "import", hostId, path: location!, scopeId }
            : {
                kind: "create",
                hostId,
                parent: location!,
                name: name.trim(),
                scopeId,
              },
      );
      onDone();
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const workspaces = useWorkspaceStore.getState();
      if (action === "clone")
        await workspaces.cloneProject(location!, url.trim(), destination);
      else await workspaces.createProject(location!, name, destination);
      onDone();
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form onSubmit={submit} className="grid min-w-0 gap-4">
      <DialogHeader>
        <DialogTitle>{copy.addProject[action]}</DialogTitle>
        <DialogDescription>
          {[copy.workspaces.addLocation(destinationName), host?.label]
            .filter(Boolean)
            .join(" · ")}
        </DialogDescription>
      </DialogHeader>

      {action === "clone" && (
        <div className="grid gap-1.5">
          <Label htmlFor={`${id}-url`}>{copy.addProject.urlLabel}</Label>
          <Input
            id={`${id}-url`}
            value={url}
            autoFocus
            autoCapitalize="none"
            spellCheck={false}
            placeholder={copy.addProject.urlPlaceholder}
            onChange={(event) => {
              setUrl(event.target.value);
              setError(null);
            }}
          />
          {host && (
            <p className="text-meta text-muted-foreground">
              {copy.addProject.managedClone}
            </p>
          )}
        </div>
      )}
      {action === "create" && (
        <div className="grid gap-1.5">
          <Label htmlFor={`${id}-name`}>{copy.addProject.nameLabel}</Label>
          <Input
            id={`${id}-name`}
            value={name}
            autoFocus
            autoComplete="off"
            placeholder={copy.addProject.namePlaceholder}
            onChange={(event) => {
              setName(event.target.value);
              setError(null);
            }}
          />
        </div>
      )}

      {needsLocation && (
        <div className="grid min-w-0 gap-1.5">
          <Label>{copy.addProject.locationLabel}</Label>
          {host ? (
            <HostFolderBrowser
              alias={host.alias}
              pick={action === "open" ? "repository" : "parent"}
              value={location}
              onChange={setLocation}
            />
          ) : (
            <div className="flex items-center gap-3">
              <p
                id={`${id}-location`}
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
                aria-describedby={`${id}-location`}
                onClick={() => void chooseLocation()}
              >
                {copy.addProject.chooseLocation}
              </Button>
            </div>
          )}
        </div>
      )}

      {error && (
        <p role="alert" className="text-meta break-words text-destructive">
          {error}
        </p>
      )}

      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onBack}>
          {copy.addProject.back}
        </Button>
        <Button type="submit" disabled={!canSubmit}>
          {action === "open"
            ? copy.addProject.submitOpen
            : action === "create"
              ? copy.addProject.submitCreate
              : busy
                ? copy.addProject.cloning
                : copy.addProject.submitClone}
        </Button>
      </DialogFooter>
    </form>
  );
}
