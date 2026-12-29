/**
 * Terminals need Ctrl+T, Ctrl+W, Ctrl+N and Ctrl+B for themselves (transpose,
 * delete word, history, cursor), so outside macOS the shortcuts that collide
 * with a shell key use Ctrl+Shift. The rest use plain Ctrl, like Cmd on macOS.
 */
export type ShortcutAction =
  | "newTerminal"
  | "closeTerminal"
  | "newWorktree"
  | "toggleSidebar"
  | "openSettings"
  | "toggleFilesPanel"
  | "toggleTerminal"
  | "switchWorkspace";

interface ShortcutDefinition {
  key: string;
  /** Whether a shell already uses plain Ctrl+key, so Shift must be added outside macOS. */
  shellKey: boolean;
  /** Leaves Cmd+F available for Find on macOS. */
  shiftOnMac?: boolean;
}

const SHORTCUTS: Record<ShortcutAction, ShortcutDefinition> = {
  newTerminal: { key: "t", shellKey: true },
  closeTerminal: { key: "w", shellKey: true },
  newWorktree: { key: "n", shellKey: true },
  toggleSidebar: { key: "b", shellKey: true },
  openSettings: { key: ",", shellKey: false },
  toggleFilesPanel: { key: "e", shellKey: true },
  toggleTerminal: { key: "`", shellKey: false },
  switchWorkspace: { key: "o", shellKey: true },
};

const ACTIONS = Object.keys(SHORTCUTS) as ShortcutAction[];

export function isMacPlatform(): boolean {
  return /Mac|iPhone|iPad/.test(navigator.userAgent);
}

type KeyEventLike = Pick<
  KeyboardEvent,
  "key" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey"
> & { code?: string };

function modifiersMatch(
  event: KeyEventLike,
  definition: ShortcutDefinition,
  mac: boolean,
): boolean {
  if (event.altKey) return false;
  if (mac)
    return (
      event.metaKey &&
      !event.ctrlKey &&
      event.shiftKey === (definition.shiftOnMac ?? false)
    );
  return (
    event.ctrlKey && !event.metaKey && event.shiftKey === definition.shellKey
  );
}

export function matchShortcut(
  event: KeyEventLike,
  mac = isMacPlatform(),
): ShortcutAction | null {
  const key = event.key.toLowerCase();
  // Some layouts make the backquote a dead key; its place on the keyboard still names it.
  const at = event.code === "Backquote" ? "`" : key;
  return (
    ACTIONS.find(
      (action) =>
        (SHORTCUTS[action].key === key || SHORTCUTS[action].key === at) &&
        modifiersMatch(event, SHORTCUTS[action], mac),
    ) ?? null
  );
}

export function shortcutLabel(
  action: ShortcutAction,
  mac = isMacPlatform(),
): string {
  const { key, shellKey, shiftOnMac } = SHORTCUTS[action];
  const shown = key.toUpperCase();
  if (mac) return `${shiftOnMac ? "⌘⇧" : "⌘"}${shown}`;
  return shellKey ? `Ctrl+Shift+${shown}` : `Ctrl+${shown}`;
}

/** Cmd+1–9 on macOS, Ctrl+1–9 elsewhere: the workspace at that position. */
export function workspaceNumber(
  event: KeyEventLike,
  mac = isMacPlatform(),
): number | null {
  if (!/^[1-9]$/.test(event.key)) return null;
  return modifiersMatch(event, { key: event.key, shellKey: false }, mac)
    ? Number(event.key)
    : null;
}
