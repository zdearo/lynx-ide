import { useWorkspaceStore } from "@/workspace/workspace-store";

/** The store changes before React hides the old worktree and moves browser focus. */
export function canUseTerminalSurface(element: HTMLElement): boolean {
  const worktree = element.closest<HTMLElement>("[data-terminal-worktree]");
  return (
    element.isConnected &&
    (!worktree ||
      worktree.dataset.terminalWorktree ===
        useWorkspaceStore.getState().selectedWorktreePath) &&
    !element.closest("[inert]") &&
    getComputedStyle(element).visibility === "visible"
  );
}

export function guardTerminalInput(element: HTMLElement): () => void {
  // Block user events at the DOM boundary, not xterm.onData: hidden PTYs still need terminal protocol replies.
  const inputEvents = [
    "keydown",
    "keypress",
    "keyup",
    "paste",
    "beforeinput",
    "input",
    "compositionstart",
    "compositionupdate",
    "compositionend",
  ];
  const guard = (event: Event) => {
    if (canUseTerminalSurface(element)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  for (const event of inputEvents) {
    element.addEventListener(event, guard, { capture: true, passive: false });
  }
  return () => {
    for (const event of inputEvents) {
      element.removeEventListener(event, guard, true);
    }
  };
}
