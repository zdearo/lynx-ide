import { bindings, defineConfig, exports } from "cf/config";

const hostname = "github-broker.zdearo.dev";

export default defineConfig({
  worker: {
    name: "lynx-github-broker",
    entrypoint: "src/index.ts",
    compatibilityDate: "2026-10-01",
    workersDev: false,
    previewUrls: false,
    observability: { enabled: false },
    domains: [hostname],
    env: {
      GITHUB_PUBLIC_ORIGIN: bindings.text(`https://${hostname}`),
      OAUTH_LIMIT: bindings.rateLimit({
        namespace: "1001",
        simple: { limit: 20, period: 60 },
      }),
      API_LIMIT: bindings.rateLimit({
        namespace: "1002",
        simple: { limit: 120, period: 60 },
      }),
    },
    exports: { GitHubBroker: exports.durableObject({ storage: "sqlite" }) },
  },
});
