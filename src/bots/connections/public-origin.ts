const KEY = "lynx.bots.webhookPublicOrigin";

/**
 * The optional public HTTPS origin is a global, frontend-only preference: it only
 * builds the URL shown for copying and never reaches the receiver. An empty value
 * means "no global origin"; connections created with their own origin keep it as
 * the fallback shown by the panel.
 */
export function normalizePublicOrigin(value: string): string | null {
  const trimmed = value.trim();
  if (!trimmed) return "";
  try {
    const url = new URL(trimmed);
    if (
      url.protocol !== "https:" ||
      !url.hostname ||
      url.username ||
      url.password ||
      (url.pathname !== "" && url.pathname !== "/") ||
      url.search ||
      url.hash
    ) {
      return null;
    }
    return url.origin;
  } catch {
    return null;
  }
}

export function loadPublicOrigin(): string {
  try {
    return normalizePublicOrigin(window.localStorage.getItem(KEY) ?? "") ?? "";
  } catch {
    return "";
  }
}

export function savePublicOrigin(origin: string) {
  try {
    window.localStorage.setItem(KEY, origin);
  } catch {
    // Storage unavailable (private mode): the in-memory state still applies this session.
  }
}

export function hookIdOf(url: string | null | undefined): string | undefined {
  return url?.split("/").pop() || undefined;
}

/** The global origin wins when set; otherwise the connection's own URL is the fallback. */
export function publicCopyUrl(
  origin: string,
  localUrl: string | null | undefined,
  fallback: string,
): string {
  const hook = hookIdOf(localUrl);
  return origin && hook ? `${origin}/hooks/${hook}` : fallback;
}
