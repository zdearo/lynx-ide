import { Fragment, useEffect, useEffectEvent, useRef, useState } from "react";
import { DotsThreeIcon } from "@phosphor-icons/react";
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
import {
  SidebarEntityIcon,
  SidebarIconGlyph,
} from "@/sidebar-icons/SidebarEntityIcon";
import { SidebarIconDialog } from "@/sidebar-icons/SidebarIconDialog";
import { sidebarIconCopy } from "@/ui-copy/sidebar-icons";
import { useBrowserStore } from "@/browser/browser-store";
import { useNavigationStore } from "@/navigation/navigation-store";
import {
  matchShortcut,
  shortcutLabel,
  workspaceNumber,
} from "@/platform-shortcuts";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { useProjectFilterStore } from "@/workspace/projects/project-filter-store";
import { useWorkspaceScopes } from "@/workspace/projects/use-workspace-scopes";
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

/** The current workspace, in the window's top strip: Ctrl/Cmd+Shift+O opens it, Ctrl/Cmd+1–9 switches. */
export function WorkspaceSwitcher() {
  const { options: scopes, active, attention } = useWorkspaceScopes();
  const loaded = useWorkspaceStore((state) => state.loaded);
  if (!loaded || !active) return null;
  return <Switcher scopes={scopes} active={active} attention={attention} />;
}

function Switcher({
  scopes,
  active,
  attention,
}: {
  scopes: ProjectScope[];
  active: ProjectScope;
  attention: ReadonlySet<ScopeId>;
}) {
  const [open, setOpen] = useState(false);
  const [iconFor, setIconFor] = useState<Folder | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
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
    switchTo(scopeId);
  }

  const onKey = useEffectEvent((event: KeyboardEvent) => {
    const settings = useNavigationStore.getState().settingsOpen;
    const target = event.target instanceof Element ? event.target : null;
    if (settings || target?.closest('[role="dialog"], [role="alertdialog"]'))
      return;
    if (matchShortcut(event) === "switchWorkspace") {
      setOpen((value) => !value);
    } else {
      const number = workspaceNumber(event);
      const scope = number === null ? undefined : scopes[number - 1];
      if (!scope || target?.closest("[data-browser-instance-pane]")) return;
      setOpen(false);
      choose(scope.workspace?.id ?? null);
    }
    event.preventDefault();
    event.stopPropagation();
  });
  useEffect(() => {
    const listen = (event: KeyboardEvent) => onKey(event);
    window.addEventListener("keydown", listen, { capture: true });
    return () =>
      window.removeEventListener("keydown", listen, { capture: true });
  }, []);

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
    <div className="flex min-w-0 shrink-0 text-ui font-medium">
      <ContextMenu>
        <DropdownMenu open={open} onOpenChange={setOpen}>
          <ContextMenuTrigger asChild>
            <span className="inline-flex min-w-0 max-w-48">
              <DropdownMenuTrigger asChild>
                <button
                  ref={trigger}
                  type="button"
                  aria-label={copy.workspaces.switch(name)}
                  aria-description={
                    away ? copy.workspaces.awayAttention : undefined
                  }
                  title={`${name} (${shortcutLabel("switchWorkspace")})`}
                  className="flex h-7 max-w-full items-center gap-1.5 rounded-md px-2 hover:bg-muted focus-visible:outline-2 focus-visible:outline-ring data-[state=open]:bg-muted"
                >
                  <WorkspaceIcon id={id} />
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
            className="max-h-[var(--radix-dropdown-menu-content-available-height)] min-w-52 max-w-[min(20rem,calc(100vw-1rem))] overflow-y-auto"
          >
            <DropdownMenuRadioGroup
              value={id ?? ""}
              onValueChange={(value) => choose(value || null)}
            >
              {scopes.map(({ workspace }) => {
                const scopeId = workspace?.id ?? null;
                const scopeOwner = ownerOfWorkspace(windows, scopeId);
                const label = workspace?.name ?? copy.workspaces.unassigned;
                return (
                  <div key={scopeId ?? ""} role="none" className="relative">
                    <DropdownMenuRadioItem
                      value={scopeId ?? ""}
                      // The current one is filled, not ticked. The right side is the row's own menu.
                      className="h-7 pr-9 data-[state=checked]:bg-foreground/10 **:data-[slot=dropdown-menu-radio-item-indicator]:hidden"
                    >
                      <WorkspaceIcon id={scopeId} />
                      <span className="min-w-0 flex-1 truncate">{label}</span>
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
                    {workspace && (
                      <DropdownMenuSub>
                        <DropdownMenuSubTrigger
                          aria-label={copy.workspaces.actions(label)}
                          // A button, not a hover submenu: only a click or the keyboard opens it.
                          onPointerMove={(event) => event.preventDefault()}
                          className="absolute inset-y-0 right-0 size-7 justify-center p-0 [&>svg:last-child]:hidden"
                        >
                          <DotsThreeIcon weight="bold" />
                        </DropdownMenuSubTrigger>
                        <DropdownMenuSubContent className="min-w-40">
                          <DropdownMenuItem
                            onSelect={() =>
                              askFolderDialog({
                                mode: "rename",
                                folder: workspace,
                              })
                            }
                          >
                            {copy.workspaces.rename}
                          </DropdownMenuItem>
                          <DropdownMenuItem
                            onSelect={() => setIconFor(workspace)}
                          >
                            {sidebarIconCopy.change}
                          </DropdownMenuItem>
                          <DropdownMenuItem
                            variant="destructive"
                            onSelect={() => askDeleteFolder(workspace)}
                          >
                            {copy.workspaces.delete}
                          </DropdownMenuItem>
                        </DropdownMenuSubContent>
                      </DropdownMenuSub>
                    )}
                  </div>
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
            {active.linkedRoots.length > 0 && <DropdownMenuSeparator />}
            {active.linkedRoots.map((folder) => (
              <Fragment key={folder.id}>
                <DropdownMenuItem
                  title={folder.sourcePath ?? undefined}
                  onSelect={() => void rescan(folder)}
                >
                  <span className="truncate">
                    {copy.folders.rescanNamed(folder.name)}
                  </span>
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => askUnlinkFolder(folder)}>
                  <span className="truncate">
                    {copy.folders.unlinkNamed(folder.name)}
                  </span>
                </DropdownMenuItem>
              </Fragment>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
        <ContextMenuContent className="min-w-44">
          <WindowMenuEntries claim={claim} variant="context" />
        </ContextMenuContent>
      </ContextMenu>
      {iconFor && (
        <SidebarIconDialog
          kind="workspace"
          id={iconFor.id}
          name={iconFor.name}
          onClose={() => setIconFor(null)}
          onRestoreFocus={() => trigger.current?.focus()}
        />
      )}
    </div>
  );
}

/** Switches this window's workspace and shows its projects. */
function switchTo(id: ScopeId) {
  useNavigationStore.getState().showProjects(true, true);
  const state = useWorkspaceStore.getState();
  if (id === state.activeWorkspaceId) return;
  const previous = state.selectedWorktreePath;
  useProjectFilterStore.getState().setFilter("all");
  state.switchWorkspace(id);
  if (previous !== useWorkspaceStore.getState().selectedWorktreePath) {
    useBrowserStore.getState().setOpen(false);
    useRightPanelStore.getState().expandSection(null);
  }
}

/** "No workspace" has no record to hang an image on, so it keeps the default. */
function WorkspaceIcon({ id }: { id: string | null }) {
  return id ? (
    <SidebarEntityIcon kind="workspace" id={id} />
  ) : (
    <SidebarIconGlyph kind="workspace" />
  );
}

function AttentionDot() {
  return (
    <span aria-hidden className="size-1.5 shrink-0 rounded-full bg-amber-400" />
  );
}
