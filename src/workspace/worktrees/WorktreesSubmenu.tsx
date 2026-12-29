import { PlusIcon, TrashIcon, LinkSimpleIcon } from "@phosphor-icons/react";

import type { WorktreeInfo } from "@/bindings";
import { useHomeBotsStore } from "@/bots/home-bots-store";
import { useChatStore } from "@/chat/chat-store";
import {
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
} from "@/components/ui/dropdown-menu";
import { useDialogStore } from "@/dialog-store";
import { useEditorStore } from "@/editor/editor-store";
import { copy } from "@/ui-copy";
import { remoteCopy } from "@/ui-copy/remote";
import { WindowMenu } from "@/windows/WindowMenu";
import { StateDot } from "@/workspace/worktrees/StateDot";
import { worktreeLabel } from "@/workspace/worktrees/worktree-label";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** A project's worktrees inside its menu, each with what can be done with it. */
export function WorktreesSubmenu({
  repoId,
  worktrees,
  runningByPath,
}: {
  repoId: string;
  worktrees: WorktreeInfo[];
  runningByPath: ReadonlyMap<string, number>;
}) {
  const askRemoveWorktree = useDialogStore((state) => state.askRemoveWorktree);
  const askWorktreePreview = useDialogStore(
    (state) => state.askWorktreePreview,
  );
  const newSession = (path: string) => {
    useHomeBotsStore.getState().leave();
    useWorkspaceStore.getState().selectWorktree(path);
    useEditorStore.getState().show(path, null);
    useChatStore.getState().fresh(path);
  };

  return (
    <DropdownMenuSub>
      <DropdownMenuSubTrigger>{copy.sessions.worktrees}</DropdownMenuSubTrigger>
      <DropdownMenuSubContent className="max-h-80 min-w-52 overflow-y-auto">
        {worktrees.map((worktree) => {
          const running = runningByPath.get(worktree.path) ?? 0;
          return (
            <DropdownMenuSub key={worktree.path}>
              <DropdownMenuSubTrigger>
                <StateDot state={running > 0 ? "running" : "idle"} />
                <span className="max-w-56 truncate">
                  {worktreeLabel(worktree).text}
                </span>
                <span className="sr-only">
                  {running > 0
                    ? copy.worktree.runningTerminals(running)
                    : copy.worktree.noTerminals}
                </span>
              </DropdownMenuSubTrigger>
              <DropdownMenuSubContent className="min-w-44">
                <DropdownMenuItem onSelect={() => newSession(worktree.path)}>
                  {copy.sessions.new}
                </DropdownMenuItem>
                {worktree.destination && (
                  <DropdownMenuItem
                    onSelect={() => askWorktreePreview(worktree)}
                  >
                    <LinkSimpleIcon aria-hidden />
                    {remoteCopy.worktreePreview}
                  </DropdownMenuItem>
                )}
                <WindowMenu
                  claim={{ kind: "worktree", id: worktree.path }}
                  variant="dropdown"
                />
                {!worktree.isMain && (
                  <>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem
                      variant="destructive"
                      onSelect={() => askRemoveWorktree({ repoId, worktree })}
                    >
                      <TrashIcon aria-hidden />
                      {copy.worktree.remove}
                    </DropdownMenuItem>
                  </>
                )}
              </DropdownMenuSubContent>
            </DropdownMenuSub>
          );
        })}
        <DropdownMenuSeparator />
        <DropdownMenuItem
          onSelect={() => useWorkspaceStore.getState().openNewWorktree(repoId)}
        >
          <PlusIcon aria-hidden />
          {copy.repo.newWorktree}
        </DropdownMenuItem>
      </DropdownMenuSubContent>
    </DropdownMenuSub>
  );
}
