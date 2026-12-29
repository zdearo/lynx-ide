import { useBrowserStore } from "@/browser/browser-store";
import { useEditorStore } from "@/editor/editor-store";
import { useInboxStore } from "@/inbox/inbox-store";
import { useNavigationStore } from "@/navigation/navigation-store";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { useTeamStore } from "@/team/team-store";
import { useWindowStore } from "@/windows/window-store";
import { ownerOfWorktree } from "@/windows/window-ownership";
import { projectScopes } from "@/workspace/projects/project-scopes";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** Takes the user to where an inbox item happened: its workspace, worktree and terminal. */
export function revealInProject(path: string, sessionId?: string) {
  const { repos, folders, worktrees } = useWorkspaceStore.getState();
  const windows = useWindowStore.getState();
  const owner = ownerOfWorktree(
    windows.windows,
    { repos, folders, worktrees },
    path,
  );
  if (owner !== windows.label) {
    void windows.focus(owner).catch(() => undefined);
    return;
  }
  useInboxStore.getState().select(null);
  useNavigationStore.getState().showProjects(true, true);
  useBrowserStore.getState().setOpen(false);
  useRightPanelStore.getState().expandSection(null);
  useEditorStore.getState().show(path, null);
  const repo = repos.find((entry) =>
    worktrees[entry.id]?.some((worktree) => worktree.path === path),
  );
  if (repo) {
    const scope = projectScopes(folders, repos).byRepo.get(repo.id) ?? null;
    useWorkspaceStore.getState().switchWorkspace(scope);
  }
  useWorkspaceStore.getState().selectWorktree(path);
  if (sessionId) useTeamStore.getState().showSession(sessionId);
}
