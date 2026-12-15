import { CaretDownIcon } from "@/components/icons/line-icons";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useDialogStore } from "@/dialog-store";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";
import type { Folder } from "@/bindings";
import type { ProjectScope, ScopeId } from "./project-scopes";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { WindowOwnerBadge } from "@/windows/WindowOwnerBadge";
import { WindowMenu, WindowMenuEntries } from "@/windows/WindowMenu";
import { ownerOfWorkspace } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";
import { toast } from "sonner";

export function WorkspaceSwitcher({
  scopes,
  active,
  attention,
  onSwitch,
}: {
  scopes: ProjectScope[];
  active: ProjectScope;
  attention: ReadonlySet<ScopeId>;
  onSwitch: (id: ScopeId) => void;
}) {
  const name = active.workspace?.name ?? copy.workspaces.unassigned;
  const id = active.workspace?.id ?? null;
  const askFolderDialog = useDialogStore((s) => s.askFolderDialog);
  const askDeleteFolder = useDialogStore((s) => s.askDeleteFolder);
  const askUnlinkFolder = useDialogStore((s) => s.askUnlinkFolder);
  const windowLabel = useWindowStore((state) => state.label);
  const windows = useWindowStore((state) => state.windows);
  const claim = { kind: "workspace" as const, id: id ?? "" };
  const activeOwner = ownerOfWorkspace(windows, id);
  const away = [...attention].some((scope) => scope !== id);

  function choose(scopeId: ScopeId) {
    const state = useWindowStore.getState();
    const owner = ownerOfWorkspace(state.windows, scopeId);
    if (owner !== state.label) {
      void state.focus(owner).catch((error: unknown) => {
        toast.error(copy.windows.showFailed, {
          description: errorMessage(error),
        });
      });
      return;
    }
    onSwitch(scopeId);
  }

  async function rescan(folder: Folder) {
    try {
      const changed = await useWorkspaceStore
        .getState()
        .rescanLinkedFolder(folder.id);
      toast.success(
        changed ? copy.folders.rescanFound : copy.folders.rescanned,
      );
    } catch (error) {
      toast.error(copy.folders.syncFailed, {
        description: errorMessage(error),
      });
    }
  }

  return (
    <h2 className="min-w-0 text-ui font-semibold">
      <ContextMenu>
        <DropdownMenu>
          <ContextMenuTrigger asChild>
            <span className="inline-flex min-w-0 max-w-full">
              <DropdownMenuTrigger asChild>
                <button
                  type="button"
                  aria-label={copy.workspaces.switch(name)}
                  aria-description={
                    away ? copy.workspaces.awayAttention : undefined
                  }
                  title={name}
                  className="flex h-7 max-w-full items-center gap-1.5 rounded-md px-1.5 hover:bg-sidebar-accent data-[state=open]:bg-sidebar-accent"
                >
                  <span className="truncate">{name}</span>
                  {activeOwner !== windowLabel && (
                    <WindowOwnerBadge owner={activeOwner} />
                  )}
                  <CaretDownIcon
                    aria-hidden
                    className="size-3.5 shrink-0 text-muted-foreground"
                  />
                  {away && <AttentionDot />}
                </button>
              </DropdownMenuTrigger>
            </span>
          </ContextMenuTrigger>
          <DropdownMenuContent
            aria-label={copy.workspaces.title}
            align="start"
            className="max-h-[var(--radix-dropdown-menu-content-available-height)] min-w-44 max-w-[min(20rem,calc(100vw-1rem))] overflow-y-auto"
          >
            <DropdownMenuRadioGroup
              value={id ?? ""}
              onValueChange={(value) => choose(value || null)}
            >
              {scopes.map(({ workspace }) => {
                const scopeId = workspace?.id ?? null;
                const scopeOwner = ownerOfWorkspace(windows, scopeId);
                return (
                  <DropdownMenuRadioItem
                    key={scopeId ?? ""}
                    value={scopeId ?? ""}
                  >
                    <span className="min-w-0 flex-1 truncate">
                      {workspace?.name ?? copy.workspaces.unassigned}
                    </span>
                    {scopeOwner !== windowLabel && (
                      <WindowOwnerBadge owner={scopeOwner} />
                    )}
                    {attention.has(scopeId) && (
                      <>
                        <AttentionDot />
                        <span className="sr-only">
                          {copy.workspaces.attention}
                        </span>
                      </>
                    )}
                  </DropdownMenuRadioItem>
                );
              })}
            </DropdownMenuRadioGroup>
            <DropdownMenuSeparator />
            <DropdownMenuItem
              onSelect={() =>
                askFolderDialog({ mode: "create", parentId: null })
              }
            >
              {copy.workspaces.create}
            </DropdownMenuItem>
            <WindowMenu claim={claim} variant="dropdown" />
            {active.workspace && (
              <DropdownMenuSub>
                <DropdownMenuSubTrigger>
                  {copy.workspaces.manage}
                </DropdownMenuSubTrigger>
                <DropdownMenuSubContent className="min-w-40">
                  <DropdownMenuItem
                    onSelect={() =>
                      askFolderDialog({
                        mode: "rename",
                        folder: active.workspace!,
                      })
                    }
                  >
                    {copy.workspaces.rename}
                  </DropdownMenuItem>
                  {active.linkedRoots.map((folder) => (
                    <DropdownMenuSub key={folder.id}>
                      <DropdownMenuSubTrigger>
                        <span
                          className="max-w-40 truncate"
                          title={folder.sourcePath ?? undefined}
                        >
                          {folder.name}
                        </span>
                      </DropdownMenuSubTrigger>
                      <DropdownMenuSubContent>
                        <DropdownMenuItem onSelect={() => void rescan(folder)}>
                          {copy.folders.rescan}
                        </DropdownMenuItem>
                        <DropdownMenuItem
                          onSelect={() => askUnlinkFolder(folder)}
                        >
                          {copy.folders.unlink}
                        </DropdownMenuItem>
                      </DropdownMenuSubContent>
                    </DropdownMenuSub>
                  ))}
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    variant="destructive"
                    onSelect={() => askDeleteFolder(active.workspace!)}
                  >
                    {copy.workspaces.delete}
                  </DropdownMenuItem>
                </DropdownMenuSubContent>
              </DropdownMenuSub>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
        <ContextMenuContent className="min-w-44">
          <WindowMenuEntries claim={claim} variant="context" />
        </ContextMenuContent>
      </ContextMenu>
    </h2>
  );
}

function AttentionDot() {
  return (
    <span aria-hidden className="size-1.5 shrink-0 rounded-full bg-amber-400" />
  );
}
