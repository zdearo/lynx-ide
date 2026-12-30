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
import { SidebarEntityIcon } from "@/sidebar-icons/SidebarEntityIcon";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import { useChatStore } from "./chat-store";
import { QUIET_TRIGGER } from "./ModelPicker";

/** Where the first message will run: the project and its worktree, changeable until it is sent. */
export function SessionPlace({ worktree }: { worktree: string }) {
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const repo = repos.find((entry) =>
    worktrees[entry.id]?.some((w) => w.path === worktree),
  );
  if (!repo) return null;
  const own = worktrees[repo.id] ?? [];
  const current = own.find((entry) => entry.path === worktree);
  const move = (path: string) => {
    useWorkspaceStore.getState().selectWorktree(path);
    useChatStore.getState().fresh(path);
  };

  return (
    <div className="mx-auto flex w-full max-w-4xl items-center gap-1 px-4 pb-[20vh]">
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="ghost"
            className={QUIET_TRIGGER}
            aria-label={copy.chat.projectLabel(repo.name)}
          >
            <SidebarEntityIcon kind="project" id={repo.id} />
            {repo.name}
            <CaretDownIcon />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" className="min-w-44">
          <DropdownMenuRadioGroup
            value={repo.id}
            onValueChange={(id) => {
              const main =
                worktrees[id]?.find((w) => w.isMain) ?? worktrees[id]?.[0];
              if (main) move(main.path);
            }}
          >
            {repos.map((entry) => (
              <DropdownMenuRadioItem
                key={entry.id}
                value={entry.id}
                disabled={!worktrees[entry.id]?.length}
              >
                <SidebarEntityIcon kind="project" id={entry.id} />
                {entry.name}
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
          <DropdownMenuSeparator />
          <DropdownMenuItem
            onSelect={() =>
              useWorkspaceStore.getState().openNewWorktree(repo.id)
            }
          >
            <PlusIcon />
            {copy.repo.newWorktree}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}
