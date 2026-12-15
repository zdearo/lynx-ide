import { isTauri } from "@tauri-apps/api/core";
import { emit, emitTo, listen } from "@tauri-apps/api/event";

import {
  applyEditorWorktrees,
  discardEditorWorktrees,
  normalizeEditorWorktreeTransfers,
  quiesceAndCaptureEditorWorktrees,
  restoreEditorWorktrees,
  resumeEditorWorktrees,
  type EditorWorktreeTransfer,
} from "@/editor/editor-transfer";
import { resumeEditorWrites, useEditorStore } from "@/editor/editor-store";
import { projectScopes } from "@/workspace/projects/project-scopes";
import { ownerOfClaimInContext } from "@/windows/window-ownership";
import { isAppWindowLabel, MAIN_WINDOW_LABEL } from "@/windows/window-identity";
import type {
  WindowClaim,
  WindowInfo,
  WindowSnapshot,
} from "@/windows/window-types";

const EVENT_NAME = "lynx-editor-transfer";
const ACK_TIMEOUT_MS = 5000;
const NEW_WINDOW_ACK_TIMEOUT_MS = 20000;
const COMMIT_TIMEOUT_MS = 25000;
const PROBE_TIMEOUT_MS = 1500;

interface OfferMessage {
  kind: "offer";
  id: string;
  from: string;
  to: string;
  claim: WindowClaim | null;
  entries: EditorWorktreeTransfer[];
  requiresCommit: boolean;
}

interface ProbeMessage {
  kind: "probe";
  from: string;
  requestId: string;
}

interface ProbeReplyMessage {
  kind: "probe-reply";
  from: string;
  to: string;
  requestId: string;
  offers: OfferMessage[];
}

interface AppliedMessage {
  kind: "applied";
  id: string;
  from: string;
  to: string;
}

interface FailedMessage {
  kind: "failed";
  id: string;
  from: string;
  to: string;
  reason: string;
}

interface CommittedMessage {
  kind: "committed";
  id: string;
  from: string;
  to: string;
  windows: WindowInfo[] | null;
}

interface DoneMessage {
  kind: "done";
  id: string;
  from: string;
  to: string;
}

interface AbortMessage {
  kind: "abort";
  id: string;
  from: string;
  to: string;
}

export type EditorTransferMessage =
  | OfferMessage
  | ProbeMessage
  | ProbeReplyMessage
  | AppliedMessage
  | FailedMessage
  | CommittedMessage
  | DoneMessage
  | AbortMessage;

export interface EditorTransferTransport {
  send(targetLabel: string, message: EditorTransferMessage): Promise<void>;
  broadcast(message: EditorTransferMessage): Promise<void>;
  listen(
    handler: (message: EditorTransferMessage) => void,
  ): Promise<() => void>;
}

type AppliedOutcome =
  { ok: true; label: string } | { ok: false; reason: string };
type CommittedOutcome =
  { ok: true; windows: WindowInfo[] | null } | { ok: false; reason: string };

interface Cell<T> {
  get(): T | undefined;
  set(value: T): void;
  wait(): Promise<T>;
}

function createCell<T>(): Cell<T> {
  let settled = false;
  let value: T | undefined;
  const waiters: ((value: T) => void)[] = [];
  return {
    get: () => (settled ? value : undefined),
    set: (next) => {
      if (settled) return;
      settled = true;
      value = next;
      for (const waiter of waiters.splice(0)) waiter(next);
    },
    wait: () => {
      if (settled) return Promise.resolve(value as T);
      return new Promise<T>((resolve) => waiters.push(resolve));
    },
  };
}

function withTimeout<T>(
  promise: Promise<T>,
  fallback: T,
  ms: number,
): Promise<T> {
  return new Promise<T>((resolve) => {
    let done = false;
    const timer = setTimeout(() => {
      if (done) return;
      done = true;
      resolve(fallback);
    }, ms);
    void promise.then((value) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      resolve(value);
    });
  });
}

let idSerial = 0;
function newId(): string {
  const crypto = globalThis.crypto as { randomUUID?: () => string } | undefined;
  return (
    crypto?.randomUUID?.() ??
    `${Date.now().toString(36)}-${++idSerial}-${Math.random()
      .toString(36)
      .slice(2)}`
  );
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

let customTransport: EditorTransferTransport | null = null;
let tauriTransport: EditorTransferTransport | null = null;

function activeTransport(): EditorTransferTransport | null {
  if (customTransport) return customTransport;
  if (!isTauri()) return null;
  if (!tauriTransport)
    tauriTransport = {
      send: (targetLabel, message) => emitTo(targetLabel, EVENT_NAME, message),
      broadcast: (message) => emit(EVENT_NAME, message),
      listen: (handler) =>
        listen<EditorTransferMessage>(EVENT_NAME, (event) =>
          handler(event.payload),
        ),
    };
  return tauriTransport;
}

async function trySend(
  targetLabel: string,
  message: EditorTransferMessage,
): Promise<boolean> {
  const transport = activeTransport();
  if (!transport) return false;
  try {
    await transport.send(targetLabel, message);
    return true;
  } catch {
    return false;
  }
}

async function tryBroadcast(message: EditorTransferMessage): Promise<boolean> {
  const transport = activeTransport();
  if (!transport) return false;
  try {
    await transport.broadcast(message);
    return true;
  } catch {
    return false;
  }
}

function moveKey(source: string, claim: WindowClaim): string {
  return `${source}\u0000${claim.kind}\u0000${claim.id}`;
}

interface SourceTransfer {
  id: string;
  kind: "move" | "close";
  claim: WindowClaim | null;
  source: string;
  target: string | null;
  entries: EditorWorktreeTransfer[];
  holdPaths: string[];
  beforeLabels: Set<string>;
  requiresCommit: boolean;
  phase: "offering" | "applied" | "committed";
  applied: Cell<AppliedOutcome>;
  committed: Cell<CommittedOutcome>;
}

interface IncomingTransfer {
  id: string;
  source: string;
  entries: EditorWorktreeTransfer[];
  previous: EditorWorktreeTransfer[];
  requiresCommit: boolean;
  phase: "applied" | "committed";
}

interface ProbeWaiter {
  remaining: Set<string>;
  resolve: () => void;
}

interface PendingClose {
  label: string;
  entries: EditorWorktreeTransfer[];
  holdPaths: string[];
  stage: "captured" | "released";
  targets: Map<string, string>;
  acceptedTargets: Set<string>;
  activeOffers: Map<string, string>;
}

let receiverLabel: string | null = null;
let receiverPromise: Promise<void> | null = null;
let stopReceiver: (() => void) | null = null;
const sourceTransfers = new Map<string, SourceTransfer>();
const moveTransferIds = new Map<string, string>();
const incoming = new Map<string, IncomingTransfer>();
const probeWaiters = new Map<string, ProbeWaiter>();
let pendingClose: PendingClose | null = null;

async function workspaceContext() {
  const { useWorkspaceStore } = await import("@/workspace/workspace-store");
  const state = useWorkspaceStore.getState();
  return {
    repos: state.repos,
    folders: state.folders,
    worktrees: state.worktrees,
  };
}

async function windowState() {
  const { useWindowStore } = await import("@/windows/window-store");
  return useWindowStore.getState();
}

async function worktreePathsForClaim(claim: WindowClaim): Promise<string[]> {
  if (claim.kind === "worktree") return [claim.id];
  if (claim.kind !== "project" && claim.kind !== "workspace") return [];
  const { useWorkspaceStore } = await import("@/workspace/workspace-store");
  const workspace = useWorkspaceStore.getState();
  const paths = new Set<string>();
  const addRepo = (repoId: string, repoPath?: string) => {
    if (repoPath) paths.add(repoPath);
    for (const worktree of workspace.worktrees[repoId] ?? [])
      paths.add(worktree.path);
  };
  if (claim.kind === "project") {
    const repo = workspace.repos.find((candidate) => candidate.id === claim.id);
    addRepo(claim.id, repo?.path);
  } else {
    const scopeId =
      claim.id === "" || claim.id === "unassigned" ? null : claim.id;
    const scope = projectScopes(workspace.folders, workspace.repos).byId.get(
      scopeId,
    );
    for (const repo of scope?.repos ?? []) addRepo(repo.id, repo.path);
  }
  return [...paths];
}

async function ownedEditorPaths(label: string): Promise<string[]> {
  const state = useEditorStore.getState();
  const candidates = Object.keys(state.files).filter(
    (path) => (state.files[path]?.length ?? 0) > 0,
  );
  if (candidates.length === 0) return [];
  if (label === MAIN_WINDOW_LABEL) return candidates;
  const windows = (await windowState()).windows;
  const context = await workspaceContext();
  return candidates.filter(
    (path) =>
      ownerOfClaimInContext(windows, context, {
        kind: "worktree",
        id: path,
      }) === label,
  );
}

function makeOffer(
  transfer: SourceTransfer,
  targetLabel: string,
): OfferMessage {
  return {
    kind: "offer",
    id: transfer.id,
    from: transfer.source,
    to: targetLabel,
    claim: transfer.claim,
    entries: transfer.entries,
    requiresCommit: transfer.requiresCommit,
  };
}

function removeSourceTransfer(id: string): void {
  sourceTransfers.delete(id);
  for (const [key, value] of moveTransferIds) {
    if (value === id) moveTransferIds.delete(key);
  }
}

async function handleOffer(message: OfferMessage): Promise<void> {
  const label = receiverLabel;
  if (!label || message.to !== label) return;
  if (!isAppWindowLabel(message.from)) return;
  if (typeof message.id !== "string" || !message.id) return;
  if (!isRecord(message) || !Array.isArray(message.entries)) return;
  const existing = incoming.get(message.id);
  if (existing) {
    if (existing.phase === "applied")
      await trySend(message.from, {
        kind: "applied",
        id: message.id,
        from: label,
        to: message.from,
      });
    return;
  }
  const entries = normalizeEditorWorktreeTransfers(message.entries);
  if (!entries || entries.length === 0) {
    await trySend(message.from, {
      kind: "failed",
      id: message.id,
      from: label,
      to: message.from,
      reason: "Invalid editor state",
    });
    return;
  }
  try {
    const previous = applyEditorWorktrees(entries);
    incoming.set(message.id, {
      id: message.id,
      source: message.from,
      entries,
      previous,
      requiresCommit: Boolean(message.requiresCommit),
      phase: "applied",
    });
    await trySend(message.from, {
      kind: "applied",
      id: message.id,
      from: label,
      to: message.from,
    });
  } catch (error) {
    await trySend(message.from, {
      kind: "failed",
      id: message.id,
      from: label,
      to: message.from,
      reason:
        error instanceof Error ? error.message : "Could not apply editor state",
    });
  }
}

function isOfferMessage(value: unknown): value is OfferMessage {
  return (
    isRecord(value) &&
    value.kind === "offer" &&
    typeof value.id === "string" &&
    typeof value.from === "string" &&
    typeof value.to === "string" &&
    isAppWindowLabel(value.from) &&
    Array.isArray(value.entries)
  );
}

async function handleMessage(raw: unknown): Promise<void> {
  if (
    !isRecord(raw) ||
    typeof raw.kind !== "string" ||
    typeof raw.from !== "string" ||
    !isAppWindowLabel(raw.from)
  )
    return;
  const label = receiverLabel;
  if (!label) return;
  if (raw.to !== undefined && raw.to !== label) return;
  switch (raw.kind) {
    case "offer":
      await handleOffer(raw as unknown as OfferMessage);
      return;
    case "applied": {
      const message = raw as unknown as AppliedMessage;
      if (typeof message.id !== "string") return;
      const transfer = sourceTransfers.get(message.id);
      if (!transfer || message.to !== transfer.source) return;
      if (!isAppWindowLabel(message.from)) return;
      if (transfer.target !== null && transfer.target !== message.from) {
        await trySend(message.from, {
          kind: "abort",
          id: transfer.id,
          from: transfer.source,
          to: message.from,
        });
        return;
      }
      transfer.target = message.from;
      if (transfer.phase === "offering") transfer.phase = "applied";
      transfer.applied.set({ ok: true, label: message.from });
      return;
    }
    case "failed": {
      const message = raw as unknown as FailedMessage;
      if (typeof message.id !== "string") return;
      const transfer = sourceTransfers.get(message.id);
      if (!transfer || message.to !== transfer.source) return;
      const reason =
        typeof message.reason === "string" && message.reason
          ? message.reason
          : "Editor transfer failed";
      transfer.applied.set({ ok: false, reason });
      if (transfer.requiresCommit)
        transfer.committed.set({ ok: false, reason });
      return;
    }
    case "committed": {
      const message = raw as unknown as CommittedMessage;
      if (typeof message.id !== "string") return;
      const transfer = sourceTransfers.get(message.id);
      if (!transfer || message.to !== transfer.source) return;
      if (!isAppWindowLabel(message.from)) return;
      if (transfer.target !== null && transfer.target !== message.from) return;
      transfer.target = message.from;
      transfer.phase = "committed";
      if (transfer.applied.get() === undefined)
        transfer.applied.set({ ok: true, label: message.from });
      transfer.committed.set({
        ok: true,
        windows: Array.isArray(message.windows) ? message.windows : null,
      });
      return;
    }
    case "done": {
      const message = raw as unknown as DoneMessage;
      if (typeof message.id !== "string" || message.to !== label) return;
      const record = incoming.get(message.id);
      if (!record || record.source !== message.from) return;
      incoming.delete(message.id);
      return;
    }
    case "abort": {
      const message = raw as unknown as AbortMessage;
      if (typeof message.id !== "string" || message.to !== label) return;
      const record = incoming.get(message.id);
      if (!record || record.source !== message.from) return;
      restoreEditorWorktrees(record.previous);
      incoming.delete(message.id);
      return;
    }
    case "probe": {
      const message = raw as unknown as ProbeMessage;
      if (typeof message.requestId !== "string") return;
      const offers: OfferMessage[] = [];
      for (const transfer of sourceTransfers.values()) {
        if (
          transfer.kind !== "move" ||
          transfer.phase !== "offering" ||
          transfer.source !== label
        )
          continue;
        if (transfer.target !== message.from) continue;
        offers.push(makeOffer(transfer, message.from));
      }
      await trySend(message.from, {
        kind: "probe-reply",
        from: label,
        to: message.from,
        requestId: message.requestId,
        offers,
      });
      return;
    }
    case "probe-reply": {
      const message = raw as unknown as ProbeReplyMessage;
      if (message.to !== label || typeof message.requestId !== "string") return;
      const waiter = probeWaiters.get(message.requestId);
      if (!waiter) return;
      if (Array.isArray(message.offers)) {
        for (const offer of message.offers) {
          if (!isOfferMessage(offer)) continue;
          await handleOffer({ ...offer, from: message.from, to: label });
        }
      }
      waiter.remaining.delete(message.from);
      if (waiter.remaining.size === 0) waiter.resolve();
      return;
    }
  }
}

async function ensureReceiver(label: string): Promise<void> {
  if (receiverLabel === label) {
    if (receiverPromise) await receiverPromise;
    return;
  }
  if (receiverLabel !== null) {
    stopReceiver?.();
    stopReceiver = null;
    receiverPromise = null;
    incoming.clear();
  }
  receiverLabel = label;
  const transport = activeTransport();
  if (!transport) return;
  receiverPromise = transport
    .listen((message) => {
      void handleMessage(message);
    })
    .then((unlisten) => {
      stopReceiver = unlisten;
    })
    .catch(() => {
      stopReceiver = null;
      receiverPromise = null;
      if (receiverLabel === label) receiverLabel = null;
    });
  await receiverPromise;
}

/** Boot reception: installs the listener before loading, and asks other windows for offers. */
export async function prepareEditorReception(
  label: string,
  otherLabels: readonly string[],
): Promise<void> {
  if (!isAppWindowLabel(label)) return;
  await ensureReceiver(label);
  const transport = activeTransport();
  if (!transport) return;
  const expected = new Set(
    otherLabels.filter(
      (candidate) => candidate !== label && isAppWindowLabel(candidate),
    ),
  );
  if (expected.size === 0) return;
  const requestId = newId();
  const done = createCell<void>();
  probeWaiters.set(requestId, {
    remaining: expected,
    resolve: () => done.set(undefined),
  });
  await tryBroadcast({ kind: "probe", from: label, requestId });
  await withTimeout(done.wait(), undefined, PROBE_TIMEOUT_MS);
  probeWaiters.delete(requestId);
}

/** Confirms to the source windows that the new window is ready and owns their editor state. */
export async function commitEditorReception(
  label: string,
  snapshot?: Pick<WindowSnapshot, "windows">,
): Promise<void> {
  if (!isAppWindowLabel(label)) return;
  const windows = snapshot ? [...snapshot.windows] : null;
  for (const record of [...incoming.values()]) {
    if (!record.requiresCommit || record.phase !== "applied") continue;
    record.phase = "committed";
    await trySend(record.source, {
      kind: "committed",
      id: record.id,
      from: label,
      to: record.source,
      windows,
    });
  }
}

/** Puts the target back as it was when readiness fails, and tells the source to resume. */
export async function rollbackEditorReception(
  label: string,
  reason = "The new window could not be opened",
): Promise<void> {
  if (!isAppWindowLabel(label)) return;
  for (const record of [...incoming.values()]) {
    if (!record.requiresCommit || record.phase !== "applied") continue;
    restoreEditorWorktrees(record.previous);
    incoming.delete(record.id);
    await trySend(record.source, {
      kind: "failed",
      id: record.id,
      from: label,
      to: record.source,
      reason,
    });
  }
}

export function editorTransferSnapshotChanged(
  windows: readonly WindowInfo[],
): void {
  for (const transfer of sourceTransfers.values()) {
    if (transfer.kind !== "move" || transfer.target === null) continue;
    const target = transfer.target;
    const exists = windows.some((window) => window.label === target);
    if (!exists) {
      if (transfer.phase === "offering" || transfer.phase === "applied") {
        const reason = "The target window closed before taking the editor";
        if (transfer.applied.get() === undefined)
          transfer.applied.set({ ok: false, reason });
        transfer.committed.set({ ok: false, reason });
      }
      continue;
    }
    // Window ownership can change before the editor has applied the document.
    // Only the destination can acknowledge receipt of an unsaved draft.
  }
}

export async function beforeWindowMoveTransfer(
  claim: WindowClaim,
  targetLabel: string | null,
  sourceLabel: string,
): Promise<void> {
  if (!isAppWindowLabel(sourceLabel))
    throw new Error("Untrusted source window");
  if (targetLabel !== null && !isAppWindowLabel(targetLabel))
    throw new Error("Untrusted target window");
  if (targetLabel === sourceLabel) return;
  const paths = await worktreePathsForClaim(claim);
  const editor = useEditorStore.getState();
  const holdPaths = paths.filter(
    (path) => (editor.files[path]?.length ?? 0) > 0,
  );
  if (holdPaths.length === 0) return;
  const entries = await quiesceAndCaptureEditorWorktrees(holdPaths);
  if (entries.length === 0) {
    resumeEditorWorktrees(holdPaths);
    return;
  }
  const windows = (await windowState()).windows;
  const transfer: SourceTransfer = {
    id: newId(),
    kind: "move",
    claim,
    source: sourceLabel,
    target: targetLabel,
    entries,
    holdPaths,
    beforeLabels: new Set(windows.map((window) => window.label)),
    requiresCommit: targetLabel === null,
    phase: "offering",
    applied: createCell<AppliedOutcome>(),
    committed: createCell<CommittedOutcome>(),
  };
  sourceTransfers.set(transfer.id, transfer);
  moveTransferIds.set(moveKey(sourceLabel, claim), transfer.id);
  await ensureReceiver(sourceLabel);
  const transport = activeTransport();
  if (!transport) return;
  if (targetLabel === null) return;
  const sent = await trySend(targetLabel, makeOffer(transfer, targetLabel));
  if (!sent) {
    removeSourceTransfer(transfer.id);
    resumeEditorWorktrees(holdPaths);
    throw new Error(`Could not reach window ${targetLabel}`);
  }
  const outcome = await withTimeout(
    transfer.applied.wait(),
    {
      ok: false as const,
      reason: "The target window did not accept the editor state",
    },
    ACK_TIMEOUT_MS,
  );
  if (!outcome.ok) {
    await trySend(targetLabel, {
      kind: "abort",
      id: transfer.id,
      from: sourceLabel,
      to: targetLabel,
    });
    removeSourceTransfer(transfer.id);
    resumeEditorWorktrees(holdPaths);
    throw new Error(outcome.reason);
  }
  transfer.target = outcome.label;
  transfer.phase = "applied";
}

export async function afterWindowMoveTransfer(
  claim: WindowClaim,
  targetLabel: string | null,
  sourceLabel: string,
  snapshot: WindowSnapshot,
): Promise<WindowSnapshot> {
  const id = moveTransferIds.get(moveKey(sourceLabel, claim));
  if (!id) return snapshot;
  const transfer = sourceTransfers.get(id);
  if (!transfer) return snapshot;
  const transport = activeTransport();
  const entryPaths = transfer.entries.map((entry) => entry.worktreePath);
  const succeed = (next: WindowSnapshot): WindowSnapshot => {
    discardEditorWorktrees(entryPaths);
    resumeEditorWrites(transfer.holdPaths);
    removeSourceTransfer(transfer.id);
    return next;
  };
  const rollback = async (reason: string): Promise<never> => {
    const target = transfer.target ?? targetLabel;
    if (target && isAppWindowLabel(target))
      await trySend(target, {
        kind: "abort",
        id: transfer.id,
        from: sourceLabel,
        to: target,
      });
    resumeEditorWorktrees(transfer.holdPaths);
    removeSourceTransfer(transfer.id);
    throw new Error(reason);
  };
  if (!transport) return succeed(snapshot);
  if (targetLabel !== null) {
    const applied = await withTimeout(
      transfer.applied.wait(),
      {
        ok: false as const,
        reason: "The target window did not accept the editor state",
      },
      ACK_TIMEOUT_MS,
    );
    if (!applied.ok) return rollback(applied.reason);
    await trySend(targetLabel, {
      kind: "done",
      id: transfer.id,
      from: sourceLabel,
      to: targetLabel,
    });
    return succeed(snapshot);
  }
  if (transfer.target === null) {
    const created = snapshot.windows.find(
      (window) =>
        window.label !== sourceLabel &&
        !transfer.beforeLabels.has(window.label) &&
        isAppWindowLabel(window.label),
    );
    if (created) transfer.target = created.label;
  }
  const target = transfer.target;
  if (target !== null) await trySend(target, makeOffer(transfer, target));
  const applied = await withTimeout(
    transfer.applied.wait(),
    {
      ok: false as const,
      reason: "The new window did not accept the editor state",
    },
    NEW_WINDOW_ACK_TIMEOUT_MS,
  );
  if (!applied.ok) return rollback(applied.reason);
  const committed = await withTimeout(
    transfer.committed.wait(),
    {
      ok: false as const,
      reason: "The new window did not confirm the move",
    },
    COMMIT_TIMEOUT_MS,
  );
  if (!committed.ok) return rollback(committed.reason);
  const next: WindowSnapshot = committed.windows
    ? { label: sourceLabel, windows: committed.windows }
    : snapshot;
  const committedTarget = transfer.target;
  if (committedTarget !== null)
    await trySend(committedTarget, {
      kind: "done",
      id: transfer.id,
      from: sourceLabel,
      to: committedTarget,
    });
  if (transfer.target) {
    await trySend(transfer.target, {
      kind: "done",
      id: transfer.id,
      from: sourceLabel,
      to: transfer.target,
    });
  }
  return succeed(next);
}

export async function afterWindowMoveFailedTransfer(
  claim: WindowClaim,
  targetLabel: string | null,
  sourceLabel: string,
): Promise<void> {
  const id = moveTransferIds.get(moveKey(sourceLabel, claim));
  if (!id) return;
  const transfer = sourceTransfers.get(id);
  if (!transfer) return;
  const target = transfer.target ?? targetLabel;
  if (target && isAppWindowLabel(target))
    await trySend(target, {
      kind: "abort",
      id: transfer.id,
      from: sourceLabel,
      to: target,
    });
  resumeEditorWorktrees(transfer.holdPaths);
  removeSourceTransfer(transfer.id);
}

export async function beforeSecondaryWindowCloseTransfer(
  label: string,
): Promise<void> {
  if (!isAppWindowLabel(label)) return;
  if (pendingClose?.label === label) return;
  if (pendingClose) {
    if (pendingClose.stage === "captured")
      resumeEditorWorktrees(pendingClose.holdPaths);
    pendingClose = null;
  }
  const paths = await ownedEditorPaths(label);
  if (paths.length === 0) return;
  const entries = await quiesceAndCaptureEditorWorktrees(paths);
  if (entries.length === 0) {
    resumeEditorWorktrees(paths);
    return;
  }
  pendingClose = {
    label,
    entries,
    holdPaths: paths,
    stage: "captured",
    targets: new Map(),
    acceptedTargets: new Set(),
    activeOffers: new Map(),
  };
  await ensureReceiver(label);
}

function discardPendingClose(close: PendingClose): void {
  discardEditorWorktrees(close.entries.map((entry) => entry.worktreePath));
  resumeEditorWrites(close.holdPaths);
  if (pendingClose === close) pendingClose = null;
}

export async function afterSecondaryWindowReleaseTransfer(
  label: string,
  snapshot: WindowSnapshot,
): Promise<void> {
  const close = pendingClose;
  if (!close || close.label !== label) return;
  if (close.stage === "captured") {
    const context = await workspaceContext();
    for (const entry of close.entries) {
      let owner = ownerOfClaimInContext(snapshot.windows, context, {
        kind: "worktree",
        id: entry.worktreePath,
      });
      if (owner === label || !isAppWindowLabel(owner))
        owner = MAIN_WINDOW_LABEL;
      close.targets.set(entry.worktreePath, owner);
    }
    close.stage = "released";
  }
  if (!activeTransport()) {
    discardPendingClose(close);
    return;
  }
  await ensureReceiver(label);
  const groups = new Map<string, EditorWorktreeTransfer[]>();
  for (const entry of close.entries) {
    const target = close.targets.get(entry.worktreePath) ?? MAIN_WINDOW_LABEL;
    const list = groups.get(target) ?? [];
    list.push(entry);
    groups.set(target, list);
  }
  for (const [target, entries] of groups) {
    if (close.acceptedTargets.has(target)) continue;
    const id = newId();
    const transfer: SourceTransfer = {
      id,
      kind: "close",
      claim: null,
      source: label,
      target,
      entries,
      holdPaths: close.holdPaths,
      beforeLabels: new Set(),
      requiresCommit: false,
      phase: "offering",
      applied: createCell<AppliedOutcome>(),
      committed: createCell<CommittedOutcome>(),
    };
    sourceTransfers.set(id, transfer);
    close.activeOffers.set(target, id);
    const sent = await trySend(target, makeOffer(transfer, target));
    if (!sent) {
      sourceTransfers.delete(id);
      close.activeOffers.delete(target);
      throw new Error(`Could not reach window ${target}`);
    }
    const outcome = await withTimeout(
      transfer.applied.wait(),
      {
        ok: false as const,
        reason: "The destination window did not accept the editor",
      },
      ACK_TIMEOUT_MS,
    );
    if (!outcome.ok) {
      await trySend(target, {
        kind: "abort",
        id,
        from: label,
        to: target,
      });
      sourceTransfers.delete(id);
      close.activeOffers.delete(target);
      throw new Error(outcome.reason);
    }
    sourceTransfers.delete(id);
    close.activeOffers.delete(target);
    close.acceptedTargets.add(target);
    await trySend(target, { kind: "done", id, from: label, to: target });
  }
  discardPendingClose(close);
}

export async function afterSecondaryWindowReleaseFailedTransfer(
  label: string,
): Promise<void> {
  const close = pendingClose;
  if (!close || close.label !== label) return;
  if (close.stage !== "captured") return;
  pendingClose = null;
  resumeEditorWorktrees(close.holdPaths);
}

/** Test seam: replace the Tauri event transport. */
export function setEditorTransferTransportForTests(
  transport: EditorTransferTransport | null,
): void {
  customTransport = transport;
  tauriTransport = null;
}

/** Test seam: forget listeners, pending moves and staged offers. */
export function resetEditorTransferForTests(): void {
  stopReceiver?.();
  stopReceiver = null;
  receiverLabel = null;
  receiverPromise = null;
  for (const transfer of sourceTransfers.values()) {
    const reason = "Editor transfer reset";
    transfer.applied.set({ ok: false, reason });
    transfer.committed.set({ ok: false, reason });
  }
  sourceTransfers.clear();
  moveTransferIds.clear();
  incoming.clear();
  probeWaiters.clear();
  pendingClose = null;
  customTransport = null;
  tauriTransport = null;
}

/** Test seam: deliver one protocol message to this window's receiver. */
export async function receiveEditorTransferMessageForTests(
  message: EditorTransferMessage,
): Promise<void> {
  await handleMessage(message);
}
