import { browserRegistryCopy } from "@/ui-copy/browser-registry";

const copy = browserRegistryCopy.browserRegistry;
const SCHEME = /^([a-zA-Z][a-zA-Z0-9+.-]*):/;
const SEARCH_URL = "https://www.google.com/search?q=";
const DANGEROUS_SCHEMES = new Set([
  "about",
  "blob",
  "chrome",
  "chrome-extension",
  "data",
  "edge",
  "file",
  "ftp",
  "ftps",
  "intent",
  "jar",
  "javascript",
  "mailto",
  "moz-extension",
  "resource",
  "smb",
  "ssh",
  "tel",
  "vbscript",
  "view-source",
  "ws",
  "wss",
]);

export class BrowserAddressError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "BrowserAddressError";
  }
}

function invalidAddress(): BrowserAddressError {
  return new BrowserAddressError(copy.invalidAddress);
}

function unsafeAddress(): BrowserAddressError {
  return new BrowserAddressError(copy.unsafeAddress);
}

function parseWebAddress(candidate: string): string {
  let parsed: URL;
  try {
    parsed = new URL(candidate);
  } catch {
    throw invalidAddress();
  }
  if (
    (parsed.protocol !== "http:" && parsed.protocol !== "https:") ||
    parsed.hostname === ""
  ) {
    throw unsafeAddress();
  }
  return parsed.href;
}

function searchAddress(input: string): string {
  return `${SEARCH_URL}${encodeURIComponent(input)}`;
}

function hasControlCharacter(input: string): boolean {
  for (let index = 0; index < input.length; index += 1) {
    const code = input.charCodeAt(index);
    if (code <= 0x1f || code === 0x7f) return true;
  }
  return false;
}

function isIpv4(host: string): boolean {
  const parts = host.split(".");
  if (parts.length !== 4) return false;
  return parts.every((part) => /^\d{1,3}$/.test(part) && Number(part) <= 255);
}

function splitHostPort(authority: string): {
  host: string;
  port: string | null;
} {
  if (authority.startsWith("[")) {
    const end = authority.indexOf("]");
    if (end === -1) return { host: authority, port: null };
    const rest = authority.slice(end + 1);
    return {
      host: authority.slice(0, end + 1),
      port: rest.startsWith(":") ? rest.slice(1) : null,
    };
  }
  const colon = authority.lastIndexOf(":");
  if (
    colon !== -1 &&
    authority.indexOf(":") === colon &&
    /^\d+$/.test(authority.slice(colon + 1))
  ) {
    return {
      host: authority.slice(0, colon),
      port: authority.slice(colon + 1),
    };
  }
  return { host: authority, port: null };
}

/**
 * Resolves what the person typed into an address the engine can open: HTTP(S), local hosts
 * (localhost, IP literals, .local, host:port) or a search for ordinary text. Dangerous or
 * unsupported schemes are refused before anything reaches the backend.
 */
export function normalizeBrowserAddress(raw: string): string {
  const input = raw.trim();
  if (input === "" || hasControlCharacter(input)) throw invalidAddress();
  if (input.toLowerCase() === "about:blank") return "about:blank";

  const schemeMatch = SCHEME.exec(input);
  if (schemeMatch) {
    const scheme = schemeMatch[1].toLowerCase();
    const rest = input.slice(schemeMatch[0].length);
    if (scheme === "http" || scheme === "https") return parseWebAddress(input);
    if (scheme === "about" || DANGEROUS_SCHEMES.has(scheme)) {
      throw unsafeAddress();
    }
    const portLike = /^\d+([/?#]|$)/.test(rest);
    const spaced = /^\s/.test(rest);
    if (!portLike && !spaced) throw unsafeAddress();
  }

  if (/\s/.test(input)) return searchAddress(input);
  if (input.startsWith("//")) return parseWebAddress(`https:${input}`);

  const authority = input.split(/[/?#]/, 1)[0] ?? "";
  if (authority === "") return searchAddress(input);
  const at = authority.lastIndexOf("@");
  const hostPort = at === -1 ? authority : authority.slice(at + 1);
  if (hostPort === "") throw invalidAddress();
  if (hostPort.startsWith(":") || hostPort.startsWith("/")) {
    throw invalidAddress();
  }

  const { host, port } = splitHostPort(hostPort);
  if (host === "" || host === "[]") throw invalidAddress();
  const hostLower = host.toLowerCase().replace(/\.$/, "");
  const bracketedIpv6 = hostLower.startsWith("[") && hostLower.endsWith("]");
  const local =
    hostLower === "localhost" ||
    hostLower.endsWith(".localhost") ||
    hostLower.endsWith(".local") ||
    isIpv4(hostLower) ||
    bracketedIpv6;
  const hasPort = port !== null;
  const hasPath = /[/?#]/.test(input.slice(authority.length));
  const dotted = hostLower.includes(".");
  if (!local && !dotted && !hasPort && !hasPath) {
    return searchAddress(input);
  }
  const scheme = local || !dotted ? "http" : "https";
  return parseWebAddress(`${scheme}://${input}`);
}
