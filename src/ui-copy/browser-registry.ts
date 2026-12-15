export const browserRegistryCopy = {
  browserRegistry: {
    loading: "Loading browser…",
    missing: "This browser is not available.",
    errorTitle: "The browser could not complete that action.",
    dismiss: "Dismiss",
    retry: "Try again",
    invalidAddress: "Enter a web address or search text.",
    unsafeAddress: "Only http and https addresses can be opened.",
    moveScope:
      "Tabs can only move between browsers with the same owner and profile.",
    personalAgent: "Personal browser tabs cannot be assigned to an agent.",
    instanceNotFound: "That browser was not found.",
    tabNotFound: "That browser tab was not found.",
    engine: {
      missingTitle: "The browser needs its engine",
      missingBody:
        "The browser runs as a separate program that is downloaded once and kept on this computer.",
      outdatedTitle: "The browser engine needs an update",
      outdatedBody:
        "The installed engine was made for another version of Lynx. Download the one that matches.",
      install: "Download the engine",
      update: "Update the engine",
      retry: "Try the download again",
    },
  },
} as const;
