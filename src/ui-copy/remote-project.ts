export const remoteProjectCopy = {
  chooseHost: "Choose machine",
  where: "Machine",
  local: "This computer",
  preparing: "Preparing…",
  failed: "Could not prepare",
  remoteLocation: (host: string) => `SSH · ${host}`,
} as const;
