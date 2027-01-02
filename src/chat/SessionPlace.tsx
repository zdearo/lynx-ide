import { CaretDownIcon, GitBranchIcon, PlusIcon } from "@phosphor-icons/react";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useWatchMachines, WorktreeMachine } from "@/remote/MachineBadge";
import { SidebarEntityIcon } from "@/sidebar-icons/SidebarEntityIcon";
import { copy } from "@/ui-copy";
import { ownerOfRepo, ownerOfWorktree } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import { useChatStore } from "./chat-store";
import { QUIET_TRIGGER } from "./ModelPicker";

/** Where the first message will run: the project and its worktree, changeable until it is sent. */
export function SessionPlace({ worktree }: { worktree: string }) {
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const folders = useWorkspaceStore((state) => state.folders);
  const windows = useWindowStore((state) => state.windows);
  const label = useWindowStore((state) => state.label);
  const context = { repos, folders, worktrees };
  useWatchMachines(
    Object.values(worktrees)
      .flat()
      .flatMap((entry) => entry?.destination?.hostId ?? []),
  );
  // Only what this window holds can be picked.
  const ownedOf = (id: string) =>
    (worktrees[id] ?? []).filter(
      (entry) => ownerOfWorktree(windows, context, entry.path) === label,
    );
  const repo = repos.find((entry) =>
    worktrees[entry.id]?.some((w) => w.path === worktree),
  );
  if (!repo) return null;
  const own = ownedOf(repo.id);
  const current = own.find((entry) => entry.path === worktree);
  const move = (path: string) => {
    useWorkspaceStore.getState().selectWorktree(path);
    useChatStore.getState().fresh(path);
  };

  return (
    <div className="mx-auto flex w-full max-w-4xl items-center gap-1 px-4">
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="ghost"
            className={QUIET_TRIGGER}
            aria-label={copy.chat.projectLabel(repo.name)}
          >
            <SidebarEntityIcon kind="project" id={repo.id} />
            {repo.name}
            <WorktreeMachine path={worktree} />
            <CaretDownIcon />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" className="min-w-44">
          <DropdownMenuRadioGroup
            value={repo.id}
            onValueChange={(id) => {
              const owned = ownedOf(id);
              const main = owned.find((w) => w.isMain) ?? owned[0];
              if (main) move(main.path);
            }}
          >
            {repos
              .filter((entry) => ownedOf(entry.id).length > 0)
              .map((entry) => (
                <DropdownMenuRadioItem key={entry.id} value={entry.id}>
                  <SidebarEntityIcon kind="project" id={entry.id} />
                  {entry.name}
                  <WorktreeMachine
                    path={(worktrees[entry.id] ?? [])[0]?.path ?? ""}
                  />
                </DropdownMenuRadioItem>
              ))}
          </DropdownMenuRadioGroup>
        </DropdownMenuContent>
      </DropdownMenu>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="ghost"
            className={QUIET_TRIGGER}
            aria-label={copy.chat.placeLabel}
            title={worktree}
          >
            <GitBranchIcon />
            {current?.branch ?? current?.name}
            <CaretDownIcon />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" className="min-w-52">
          <DropdownMenuRadioGroup value={worktree} onValueChange={move}>
            {own.map((entry) => (
              <DropdownMenuRadioItem key={entry.path} value={entry.path}>
                {entry.branch ?? entry.name}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
          {/* A new worktree belongs to whoever holds the project. */}
          {ownerOfRepo(windows, context, repo.id) === label && (
            <>
              <DropdownMenuSeparator />
              <DropdownMenuItem
                onSelect={() =>
                  useWorkspaceStore.getState().openNewWorktree(repo.id)
                }
              >
                <PlusIcon />
                {copy.repo.newWorktree}
              </DropdownMenuItem>
            </>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}
