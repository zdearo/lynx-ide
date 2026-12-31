/**
 * A widget that loops freezes the whole window (WebKitGTK runs the frame in the app's process). It
 * stays marked until it answers, so the next time the app opens it waits for the person instead.
 * shortcut: only catches a loop in the first second, until the frame can run in its own process.
 */
const STORE = "lynx.widget.pending";
/** Marked in this run of the app: still loading, not frozen. */
const running = new Set<string>();

function read(): string[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(STORE) ?? "[]");
    return Array.isArray(stored) ? (stored as string[]) : [];
  } catch {
    return [];
  }
}

function write(ids: string[]) {
  try {
    localStorage.setItem(STORE, JSON.stringify(ids.slice(-20)));
  } catch {
    // Without storage the widget still runs; only the recovery is lost.
  }
}

export function widgetId(html: string): string {
  let hash = 0;
  for (let i = 0; i < html.length; i++) {
    hash = (Math.imul(hash, 31) + html.charCodeAt(i)) | 0;
  }
  return `${html.length}:${hash}`;
}

export function froze(id: string): boolean {
  return !running.has(id) && read().includes(id);
}

export function markRunning(id: string) {
  running.add(id);
  write([...read().filter((other) => other !== id), id]);
}

export function markAlive(id: string) {
  running.delete(id);
  write(read().filter((other) => other !== id));
}
