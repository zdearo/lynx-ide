import { toast } from "sonner";

import { commands } from "@/bindings";
import { quotePathForShell } from "@/files/shell-quote";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { activeSessionId, useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import { startTerminal } from "@/terminal/terminal-actions";

export function absolutePath(worktreePath: string, relative: string): string {
  return relative ? `${worktreePath}/${relative}` : worktreePath;
}

export async function copyToClipboard(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    toast.success(copy.files.copied);
  } catch {
    toast.error(copy.files.copyFailed);
  }
}

/** Types the path at the active terminal's prompt, without pressing Enter, so it can be part of a prompt. */
export async function sendPathToTerminal(
  worktreePath: string,
  relative: string,
): Promise<void> {
  const { sessions, activeByWorktree } = useTerminalStore.getState();
  const id = activeSessionId(sessions, activeByWorktree, worktreePath);
  const session = sessions.find((candidate) => candidate.id === id);
  if (!id || !session?.running) {
    toast.info(copy.files.noTerminal);
    return;
  }
  const windows =
    !isSshWorktreeKey(worktreePath) && /Windows/.test(navigator.userAgent);
  // The trailing space lets several paths be sent one after another.
  await commands.writeTerminal(id, `${quotePathForShell(relative, windows)} `);
}

export async function openContainingFolder(
  worktreePath: string,
  relative: string,
): Promise<void> {
  try {
    await unwrap(commands.revealInFileManager(worktreePath, relative));
  } catch (error) {
    toast.error(copy.files.openFolderFailed, {
      description: errorMessage(error),
    });
  }
}

export function quoteFilePath(relative: string): string | null {
  const windows = /Windows/.test(navigator.userAgent);
  if (
    [...relative].some(
      (char) => char.charCodeAt(0) < 32 || char.charCodeAt(0) === 127,
    ) ||
    (windows && !/^[\w ./-]+$/.test(relative))
  )
    return null;
  return quotePathForShell(relative, windows);
}

export async function openFolderInTerminal(worktree: string, path: string) {
  const quoted = quoteFilePath(`./${path}`);
  if (!quoted) {
    toast.error(copy.files.unsafeTerminalPath);
    return;
  }
  await startTerminal(worktree, `cd ${quoted}`);
}
