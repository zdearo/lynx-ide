import { botCatalog } from "@/ui-copy/bot-catalog";

export const appProviders = ["github", "linear", "sentry"] as const;
export type AppProvider = (typeof appProviders)[number];

export const connectionCatalog = [...appProviders, "webhook"] as const;
export type CatalogEntry = (typeof connectionCatalog)[number];

export function findConnections(query: string): CatalogEntry[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  return connectionCatalog.filter((entry) => {
    const { label, summary, aliases } = botCatalog.providers[entry];
    const searchable = `${label} ${summary} ${aliases}`.toLowerCase();
    return words.every((word) => searchable.includes(word));
  });
}

const providerAuthorization = {
  github: { host: "github.com", path: "/login/device" },
  linear: { host: "mcp.linear.app", path: "/authorize" },
  sentry: { host: "mcp.sentry.dev", path: "/oauth/authorize" },
} as const satisfies Record<AppProvider, { host: string; path: string }>;

export function browserSignInUrl(
  provider: AppProvider,
  input: string,
  official = false,
) {
  try {
    const url = new URL(input);
    const expected =
      provider === "github" && official
        ? { host: "github.com", path: "/login/oauth/authorize" }
        : providerAuthorization[provider];
    if (
      url.protocol === "https:" &&
      !url.port &&
      !url.username &&
      !url.password &&
      !url.hash &&
      url.hostname === expected.host &&
      url.pathname === expected.path
    ) {
      return url.href;
    }
  } catch {
    // Browser sign-in only accepts a provider-owned HTTPS endpoint.
  }
  return null;
}
