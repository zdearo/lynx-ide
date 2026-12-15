export const FOCUS_STORAGE_KEY = "lynx-ide.focusedWindow";
export const FOCUS_TTL_MS = 5000;
const HEARTBEAT_MS = 2000;

interface FocusRecord {
  label: string;
  at: number;
}

function readFocusRecord(): FocusRecord | null {
  try {
    const raw = localStorage.getItem(FOCUS_STORAGE_KEY);
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    if (
      !parsed ||
      typeof parsed !== "object" ||
      !("label" in parsed) ||
      typeof parsed.label !== "string" ||
      !("at" in parsed) ||
      typeof parsed.at !== "number"
    )
      return null;
    return { label: parsed.label, at: parsed.at };
  } catch {
    return null;
  }
}

function writeFocusRecord(label: string): void {
  try {
    localStorage.setItem(
      FOCUS_STORAGE_KEY,
      JSON.stringify({ label, at: Date.now() }),
    );
  } catch {
    // Focus coordination is best effort.
  }
}

function clearFocusRecord(label: string): void {
  try {
    const record = readFocusRecord();
    if (record?.label === label) localStorage.removeItem(FOCUS_STORAGE_KEY);
  } catch {
    // Focus coordination is best effort.
  }
}

export interface AppWindowFocusInput {
  selfFocused: boolean;
  selfLabel: string;
  focusedLabel: string | null;
  focusedAt: number | null;
  now: number;
  ttlMs?: number;
}

/**
 * Whether the app is in front, across all its windows. A recent focus heartbeat from another
 * Lynx window counts, so a notification owned by an unfocused window does not fire while the
 * person is working in another one.
 */
export function appWindowActive(input: AppWindowFocusInput): boolean {
  if (input.selfFocused) return true;
  if (!input.focusedLabel || input.focusedLabel === input.selfLabel)
    return false;
  if (input.focusedAt === null) return false;
  const ttl = input.ttlMs ?? FOCUS_TTL_MS;
  return input.now - input.focusedAt <= ttl && input.focusedAt <= input.now;
}

export function isAppWindowFocused(selfLabel: string): boolean {
  const selfFocused =
    typeof document !== "undefined" &&
    document.hasFocus() &&
    document.visibilityState === "visible";
  if (selfFocused) return true;
  const record = typeof localStorage !== "undefined" ? readFocusRecord() : null;
  return appWindowActive({
    selfFocused: false,
    selfLabel,
    focusedLabel: record?.label ?? null,
    focusedAt: record?.at ?? null,
    now: Date.now(),
  });
}

/** Announces this window as focused while it is in front, and clears it when it loses focus. */
export function startWindowFocusTracking(label: string): () => void {
  if (typeof window === "undefined" || typeof document === "undefined")
    return () => {};
  let heartbeat: ReturnType<typeof setInterval> | undefined;

  const mark = () => {
    if (document.hasFocus() && document.visibilityState === "visible")
      writeFocusRecord(label);
  };
  const startHeartbeat = () => {
    if (heartbeat !== undefined) return;
    heartbeat = setInterval(mark, HEARTBEAT_MS);
  };
  const stopHeartbeat = () => {
    if (heartbeat === undefined) return;
    clearInterval(heartbeat);
    heartbeat = undefined;
  };
  const onFocus = () => {
    mark();
    startHeartbeat();
  };
  const onBlur = () => {
    stopHeartbeat();
    clearFocusRecord(label);
  };
  const onVisibility = () => {
    if (document.visibilityState === "visible") onFocus();
    else onBlur();
  };

  window.addEventListener("focus", onFocus);
  window.addEventListener("blur", onBlur);
  document.addEventListener("visibilitychange", onVisibility);
  if (document.hasFocus() && document.visibilityState === "visible") onFocus();

  return () => {
    window.removeEventListener("focus", onFocus);
    window.removeEventListener("blur", onBlur);
    document.removeEventListener("visibilitychange", onVisibility);
    stopHeartbeat();
    clearFocusRecord(label);
  };
}
