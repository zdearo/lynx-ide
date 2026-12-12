import { botCatalog } from "@/ui-copy/bot-catalog";

export const appProviders = ["github", "linear", "sentry"] as const;
export type AppProvider = (typeof appProviders)[number];

export const connectionCatalog = [...appProviders, "webhook"] as const;
export type CatalogEntry = (typeof connectionCatalog)[number];

function matches(
  query: string,
  entry: { label: string; summary: string; aliases: string },
) {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const { label, summary, aliases } = entry;
  const searchable = `${label} ${summary} ${aliases}`.toLowerCase();
  return words.every((word) => searchable.includes(word));
}

export function findConnections(query: string): CatalogEntry[] {
  return connectionCatalog.filter((entry) =>
    matches(query, botCatalog.providers[entry]),
  );
}

const receivers = ["githubEvents", "github", "generic"] as const;
export function findReceivers(query: string) {
  return receivers.filter((kind) => {
    const entry =
      kind === "generic"
        ? botCatalog.providers.webhook
        : botCatalog.receivers[kind];
    return matches(query, {
      ...entry,
      aliases: entry.aliases + " webhook webhooks",
    });
  });
}

const providerAuthorization = {
  github: { host: "github.com", path: "/login/oauth/authorize" },
  linear: { host: "mcp.linear.app", path: "/authorize" },
  sentry: { host: "mcp.sentry.dev", path: "/oauth/authorize" },
} as const satisfies Record<AppProvider, { host: string; path: string }>;

export function browserSignInUrl(provider: AppProvider, input: string) {
  try {
    const url = new URL(input);
    const expected = providerAuthorization[provider];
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
