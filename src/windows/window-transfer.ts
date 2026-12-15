import {
  afterSecondaryWindowReleaseFailedTransfer,
  afterSecondaryWindowReleaseTransfer,
  afterWindowMoveFailedTransfer,
  afterWindowMoveTransfer,
  beforeSecondaryWindowCloseTransfer,
  beforeWindowMoveTransfer,
  commitEditorReception,
  editorTransferSnapshotChanged,
  prepareEditorReception,
  rollbackEditorReception,
} from "@/windows/editor-transfer";
import type {
  WindowClaim,
  WindowInfo,
  WindowSnapshot,
} from "@/windows/window-types";

/**
 * Seam where the editor transfer module hooks into moving content between windows.
 * The editor owns the unsaved drafts, and confirms they are safe before ownership changes.
 */
export async function beforeWindowMove(
  claim: WindowClaim,
  targetLabel: string | null,
  sourceLabel: string,
): Promise<void> {
  await beforeWindowMoveTransfer(claim, targetLabel, sourceLabel);
}

export async function afterWindowMove(
  claim: WindowClaim,
  targetLabel: string | null,
  sourceLabel: string,
  snapshot: WindowSnapshot,
): Promise<WindowSnapshot> {
  return afterWindowMoveTransfer(claim, targetLabel, sourceLabel, snapshot);
}

export async function afterWindowMoveFailed(
  claim: WindowClaim,
  targetLabel: string | null,
  sourceLabel: string,
): Promise<void> {
  await afterWindowMoveFailedTransfer(claim, targetLabel, sourceLabel);
}

/** Called before a secondary window gives its claims back and closes. */
export async function beforeSecondaryWindowClose(label: string): Promise<void> {
  await beforeSecondaryWindowCloseTransfer(label);
}

export async function afterSecondaryWindowRelease(
  label: string,
  snapshot: WindowSnapshot,
): Promise<void> {
  await afterSecondaryWindowReleaseTransfer(label, snapshot);
}

export async function afterSecondaryWindowReleaseFailed(
  label: string,
): Promise<void> {
  await afterSecondaryWindowReleaseFailedTransfer(label);
}

/** Boot reception: installs the listener and asks other windows for pending editor offers. */
export async function prepareWindowReception(
  label: string,
  otherLabels: readonly string[],
): Promise<void> {
  await prepareEditorReception(label, otherLabels);
}

export async function confirmWindowReady(
  label: string,
  snapshot?: Pick<WindowSnapshot, "windows">,
): Promise<void> {
  await commitEditorReception(label, snapshot);
}

export async function abortWindowReady(
  label: string,
  reason?: string,
): Promise<void> {
  await rollbackEditorReception(label, reason);
}

export function windowSnapshotChanged(windows: readonly WindowInfo[]): void {
  editorTransferSnapshotChanged(windows);
}
