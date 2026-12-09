import type { ChangedFile } from "@/bindings";
import { useBotsStore } from "@/bots/bots-store";
import { useBrowserStore } from "@/browser/browser-store";
import type { ChangeSectionId } from "@/changes/change-sections";
import { useEditorStore } from "@/editor/editor-store";
import { useNavigationStore } from "@/navigation/navigation-store";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { useTeamStore } from "@/team/team-store";
import { useWorkbenchStore } from "@/workbench/workbench-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";

function openWorktree(path: string) {
  useWorkspaceStore.getState().selectWorktree(path);
  useNavigationStore.setState({ activeView: "projects", drawerOpen: false });
  useBrowserStore.getState().setOpen(false);
  useRightPanelStore.getState().expandSection(null);
  useEditorStore.getState().show(path, null);
}

export function openMember(path: string, memberId: string) {
  openWorktree(path);
  useWorkbenchStore.getState().hide();
  const team = useTeamStore.getState();
  void team.revealMember(memberId).then((found) => {
    if (found && useWorkspaceStore.getState().selectedWorktreePath === path)
      useTeamStore.getState().select(memberId);
  });
}

export function openNote(worktree: string, name: string) {
  openWorktree(worktree);
  useRightPanelStore.getState().show("notes", true);
  useRightPanelStore.getState().expandSection("notes");
  useTeamStore.getState().selectNote({ worktree, name });
  useWorkbenchStore.getState().hide();
}

export function openDiff(
  worktree: string,
  file: ChangedFile,
  section: ChangeSectionId,
) {
  openWorktree(worktree);
  void useEditorStore.getState().open(worktree, file.path, {
    preview: true,
    view: "diff",
    changeSection: section,
    originalPath: file.originalPath,
  });
  useWorkbenchStore.getState().hide();
}

export function openBot(id: string) {
  useBrowserStore.getState().setOpen(false);
  useRightPanelStore.getState().expandSection(null);
  useNavigationStore.setState({ activeView: "bots", drawerOpen: false });
  useBotsStore.getState().select(id);
  useWorkbenchStore.getState().hide();
}
