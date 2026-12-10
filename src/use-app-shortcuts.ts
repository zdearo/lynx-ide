import { useEffect } from "react";

import { useNavigationStore } from "@/navigation/navigation-store";
import { matchShortcut } from "@/platform-shortcuts";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { useRemoteStore } from "@/remote/remote-ipc";
import { useTeamStore } from "@/team/team-store";
import {
  requestCloseTerminal,
  startShellInSelectedWorktree,
} from "@/terminal/terminal-actions";
import { useWorkspaceStore } from "@/workspace/workspace-store";

function openNewWorktreeForSelection() {
  const { repos, worktrees, selectedWorktreePath, openNewWorktree } =
    useWorkspaceStore.getState();
  const owner = repos.find((repo) =>
    worktrees[repo.id]?.some((w) => w.path === selectedWorktreePath),
  );
  const target = owner ?? repos[0];
  if (target) openNewWorktree(target.id);
}

/** Capture phase, so the terminal never sees a key the app has claimed. */
export function useAppShortcuts(
  toggleSidebar: () => void,
  toggleFilesPanel: () => void,
) {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const action = matchShortcut(event);
      if (!action) return;
      const navigation = useNavigationStore.getState();
      if (navigation.settingsOpen) {
        // Settings obscure the workspace but do not unmount it. Its shortcuts must not change the hidden session.
        if (
          action === "openSettings" &&
          event.target instanceof Element &&
          event.target.closest("[data-settings-page]")
        ) {
          navigation.closeSettings();
        }
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      const remoteProjectId = useRemoteProjectState.getState().selectedId;
      const remoteProjectOpen =
        navigation.activeView === "projects" &&
        remoteProjectId !== null &&
        useRemoteStore
          .getState()
          .checkouts.some((checkout) => checkout.id === remoteProjectId);
      if (navigation.activeView === "remote" || remoteProjectOpen) {
        // The selected local worktree still exists behind Remote, but none
        // of its terminal or file shortcuts may operate on that hidden view.
        if (action === "openSettings" || action === "toggleSidebar") {
          event.preventDefault();
          event.stopPropagation();
          if (action === "openSettings") navigation.openSettings();
          else toggleSidebar();
        }
        return;
      }
      const team = useTeamStore.getState();
      if (action === "toggleTerminalFocus") {
        const target = event.target;
        if (
          event.isComposing ||
          event.repeat ||
          event.defaultPrevented ||
          (target instanceof Element &&
            (target.closest(
              '[role="dialog"], [role="alertdialog"], [role="menu"]',
            ) ||
              (target.closest("input, textarea, [contenteditable='true']") &&
                !target.closest(".xterm")))) ||
          !team.toggleTerminalFocus?.()
        ) {
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      const selected = team.members.find(
        (member) =>
          member.kind === "agent" &&
          member.id === team.selectedId &&
          team.openIds.includes(member.id) &&
          member.worktree === useWorkspaceStore.getState().selectedWorktreePath,
      );
      const sessionId = selected?.kind === "agent" ? selected.sessionId : null;
      if (action === "closeTerminal" && !sessionId) return;
      event.preventDefault();
      event.stopPropagation();

      switch (action) {
        case "newTerminal":
          void startShellInSelectedWorktree();
          break;
        case "closeTerminal":
          if (sessionId) requestCloseTerminal(sessionId);
          break;
        case "newWorktree":
          openNewWorktreeForSelection();
          break;
        case "toggleSidebar":
          toggleSidebar();
          break;
        case "toggleFilesPanel":
          toggleFilesPanel();
          break;
        case "openSettings":
          useNavigationStore.getState().openSettings();
          break;
      }
    };
    window.addEventListener("keydown", onKeyDown, { capture: true });
    return () =>
      window.removeEventListener("keydown", onKeyDown, { capture: true });
  }, [toggleSidebar, toggleFilesPanel]);
}
