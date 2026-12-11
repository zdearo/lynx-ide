export const callbackPath = "/v1/oauth/callback";
export const maxBody = 100_000;
export const encoder = new TextEncoder();

export class BrokerError extends Error {
  constructor(readonly status: number) {
    super("GitHub broker request failed");
  }
}

export function requireValue(
  condition: unknown,
  status = 422,
): asserts condition {
  if (!condition) throw new BrokerError(status);
}

export function response(body: unknown, status = 200): Response {
  return new Response(typeof body === "string" ? body : JSON.stringify(body), {
    status,
    headers: {
      "content-type":
        typeof body === "string"
          ? "text/html; charset=utf-8"
          : "application/json",
      "cache-control": "no-store",
      "referrer-policy": "no-referrer",
      "x-content-type-options": "nosniff",
      "content-security-policy":
        "default-src 'none'; frame-ancestors 'none'; base-uri 'none'",
    },
  });
}

export async function readJson(
  message: Request | Response,
  max: number,
  status: number,
  timeout?: number,
): Promise<unknown> {
  requireValue(
    message.body && Number(message.headers.get("content-length")) <= max,
    status,
  );
  const reader = message.body.getReader();
  const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: false });
  let length = 0;
  let text = "";
  let timedOut = false;
  const timer =
    timeout === undefined
      ? undefined
      : setTimeout(() => {
          timedOut = true;
          void reader.cancel().catch(() => {});
        }, timeout);
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      length += value.byteLength;
      requireValue(length <= max, status);
      text += decoder.decode(value, { stream: true });
    }
    requireValue(!timedOut, status);
    return JSON.parse(text + decoder.decode());
  } catch {
    void reader.cancel().catch(() => {});
    throw new BrokerError(status);
  } finally {
    if (timer !== undefined) clearTimeout(timer);
    reader.releaseLock();
  }
}

export function fields(
  value: unknown,
  required: string[],
  optional: string[] = [],
): Record<string, unknown> {
  requireValue(value && typeof value === "object" && !Array.isArray(value));
  const row = value as Record<string, unknown>;
  requireValue(required.every((key) => Object.hasOwn(row, key)));
  requireValue(
    Object.keys(row).every(
      (key) => required.includes(key) || optional.includes(key),
    ),
  );
  return row;
}

export function isId(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value > 0;
}

export function isU32(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= 0 &&
    value <= 0xffffffff
  );
}

export function isSecret(value: unknown, min = 43, max = min): value is string {
  return (
    typeof value === "string" &&
    value.length >= min &&
    value.length <= max &&
    !/[^a-zA-Z0-9_-]/.test(value)
  );
}

export function isSha(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length === 40 &&
    !/[^a-f0-9]/.test(value) &&
    /[1-9a-f]/.test(value)
  );
}

export function isOwner(value: unknown): value is string {
  return isSecret(value, 1, 100);
}

export function isRepoName(value: unknown): value is string {
  if (typeof value !== "string") return false;
  const [owner, repo, extra] = value.split("/");
  return (
    extra === undefined &&
    isOwner(owner) &&
    typeof repo === "string" &&
    repo.length > 0 &&
    repo.length <= 100 &&
    !/[^a-zA-Z0-9_.-]/.test(repo) &&
    repo !== "." &&
    repo !== ".."
  );
}

export function isPath(value: unknown): value is string {
  return (
    typeof value === "string" &&
    encoder.encode(value).length <= 1024 &&
    !/\p{Cc}/u.test(value) &&
    value.split("/").every((part) => part && part !== "." && part !== "..")
  );
}

export function base64url(bytes: Uint8Array): string {
  return btoa(String.fromCharCode(...bytes))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replace(/=+$/, "");
}

export function secret(): string {
  return base64url(crypto.getRandomValues(new Uint8Array(32)));
}

export async function digest(value: string): Promise<string> {
  return base64url(
    new Uint8Array(
      await crypto.subtle.digest("SHA-256", encoder.encode(value)),
    ),
  );
}

export function now(): number {
  return Math.floor(Date.now() / 1000);
}

export interface RepoSelection {
  installationId: number;
  repositoryId: number;
}

export interface Revision {
  headSha: string;
  baseSha: string;
}

export interface Credentials {
  access: string;
  refresh: string;
  accessUntil: number;
  refreshUntil: number;
}
