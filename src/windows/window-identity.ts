export const MAIN_WINDOW_LABEL = "main";
export const WORK_WINDOW_PREFIX = "work-";

/** Where the current webview finds its own window label, checking the query first. */
export function windowLabelFromEnvironment(): string {
  if (typeof window === "undefined") return MAIN_WINDOW_LABEL;
  try {
    const fromQuery = new URLSearchParams(window.location.search).get("window");
    if (fromQuery && isAppWindowLabel(fromQuery)) return fromQuery;
  } catch {
    // A missing location is only possible outside the app.
  }
  try {
    const internals = (
      window as unknown as {
        __TAURI_INTERNALS__?: {
          metadata?: { currentWindow?: { label?: string } };
        };
      }
    ).__TAURI_INTERNALS__;
    const fromTauri = internals?.metadata?.currentWindow?.label;
    if (fromTauri && isAppWindowLabel(fromTauri)) return fromTauri;
  } catch {
    // Outside the app there is no Tauri metadata.
  }
  return MAIN_WINDOW_LABEL;
}

export function isMainWindowLabel(label: string): boolean {
  return label === MAIN_WINDOW_LABEL;
}

/** Secondary work windows are labelled `work-<uuid>`; browser windows are not app windows. */
export function isWorkWindowLabel(label: string): boolean {
  return (
    label.startsWith(WORK_WINDOW_PREFIX) &&
    label.length > WORK_WINDOW_PREFIX.length
  );
}

export function isAppWindowLabel(label: string): boolean {
  return isMainWindowLabel(label) || isWorkWindowLabel(label);
}
