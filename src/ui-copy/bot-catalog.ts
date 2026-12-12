export const botCatalog = {
  title: "Add connection",
  description:
    "Choose what this bot can use or what can send events to its Activity.",
  search: "Search connections",
  noResults: "No matching connections.",
  apps: "Apps",
  current: "App accounts",
  mixed: "Connect an account or set up an incoming webhook.",
  events: "Incoming webhooks",
  receivers: {
    githubEvents: {
      label: "Pull requests and failed workflows",
      summary: "GitHub · Run bot triggers with repository access",
      aliases: "pr ci event automation actions triggers",
    },
    github: {
      label: "Failed workflow alerts",
      summary: "GitHub · Activity only, no account required",
      aliases: "ci workflow actions notifications",
    },
  },
  providers: {
    github: {
      label: "GitHub",
      summary: "Pull requests, checks and workflow runs",
      aliases: "code pull request pr ci workflow actions",
    },
    linear: {
      label: "Linear",
      summary: "Find and read issues",
      aliases: "issue tracker tickets project planning",
    },
    sentry: {
      label: "Sentry",
      summary: "Organizations and error issues",
      aliases: "error tracking incidents exceptions telemetry",
    },
    webhook: {
      label: "Signed custom webhook",
      summary: "Receive signed JSON from another service on this machine",
      aliases: "trigger event incoming request custom hmac",
    },
  },
  account: {
    intro: "Sign in in your browser, then choose what this bot gets access to.",
    reviewHint: "Review this account and the access granted to the bot.",
    preGrantHint:
      "Signing in did not give this bot access. Choose its access below.",
    redirectHint:
      "Sign in with the provider in your browser, then return here.",
    connect: "Connect account",
    finish: "Check connection",
    cancel: "Cancel sign-in",
    openBrowser: "Open sign-in again",
    back: "Back to catalog",
    connected: "Connected",
    pending: "Waiting for browser approval",
    noGrant: "No access for this bot",
    granted: "Available to this bot",
    grant: "Grant to this bot",
    revoke: "Revoke from this bot",
    providerGrant: {
      github:
        "Read pull requests, checks and workflows in the selected repository.",
      linear:
        "Find and read issues available to this account’s Linear workspace. This version cannot limit access to one project or team.",
      sentry:
        "Find and read issues in the organizations and projects this Sentry account can access. This version cannot limit access to one project.",
    },
    officialGitHubGrant:
      "Read pull requests, checks and workflows. With write access, the bot can post review comments as Lynx after confirmation or through an active PR trigger. No approval, merge or push.",
    githubIntro:
      "Connect with the official Lynx app, then choose one repository for this bot.",
    githubConnect: "Connect with GitHub",
    githubSteps: ["Authorize", "Connection code"],
    profileIntro:
      "Connect this account once in Lynx. Each bot needs its own grant.",
    botGrantIntro:
      "Choose what this bot can use from the account connected in Lynx.",
    botConnectIntro:
      "Connect an account for this Lynx profile, then grant this bot only what it needs.",
    signedInWithoutAccess:
      "Account connected. No bot has been given access automatically.",
    profileBadge: "Connected in Lynx",
    readOnly: "Read only",
    readAndComment: "Read and comment",
    allowComments: "Allow PR review comments",
    commentFor: (name: string) => `Allow PR review comments on ${name}`,
    revokeRepository: (name: string) => `Remove access to ${name}`,
    usedBy: (count: number) =>
      count === 0
        ? "Not used by any bot"
        : count === 1
          ? "Used by 1 bot"
          : `Used by ${count} bots`,
    repoCount: (count: number) => `${count} repositories`,
    allGranted: "This bot already has access to all available repositories.",
    githubSetup: "GitHub connection steps",
    githubUnavailable: "GitHub sign-in unavailable",
    officialGitHubUnavailable:
      "This Lynx build is missing the official GitHub service URL. An updated build is needed to connect.",
    officialConnectionCode: "Connection code",
    officialConnectionCodeHint:
      "After authorizing Lynx on GitHub, copy the code shown in your browser and paste it here.",
    officialConnectionCodePlaceholder: "Paste the code from your browser",
    verifyGitHubCode: "Verify code",
    githubGrantHint: "Choose the one repository this bot can access.",
    githubGrantedHint: "This bot can use the repository shown below.",
    officialDisconnectHint:
      "Removes access for every bot in this Lynx profile. Triggers that depend on these repository grants stop running.",
    officialDisconnected:
      "The Lynx GitHub service ended this session and removed its repository grants.",
    officialDisconnectUnconfirmed:
      "The local account was removed. If you want to revoke GitHub access now, use GitHub’s application settings.",
    loadRepositories: "Load available repositories",
    loadingRepositories: "Loading repositories…",
    refreshRepositories: "Refresh repositories",
    repository: "Repository",
    selectRepository: "Choose a repository",
    searchRepositories: "Search repositories",
    noMatchingRepositories: "No matching repositories.",
    currentRepository: "Selected",
    onlyChat: "Read-only in direct bot chats.",
    noRepositories:
      "No repositories are available. Install or configure the Lynx app on GitHub, then refresh.",
    otherSignIn: "Finish or cancel the other account sign-in first.",
    retry: "Retry loading accounts",
    account: "Account",
    grants: "Granted to this bot",
    disconnect: "Remove account from Lynx",
    disconnectTitle: "Disconnect this account?",
    disconnectHint:
      "Removes the account and its grants for all bots in this Lynx profile. Lynx will also try to revoke the saved tokens at the provider.",
    disconnectGitHubHint:
      "Removes the account and its grants for all bots in this Lynx profile. To revoke the authorization, use GitHub’s settings.",
    disconnected: "Account removed from Lynx.",
    disconnectRevoked: "The provider accepted token revocation.",
    disconnectUnconfirmed:
      "The provider did not confirm revocation. You can revoke the connection in its settings.",
    disconnectGitHub:
      "To revoke access on GitHub, choose your app under Authorized GitHub Apps and select Revoke.",
    githubAuthorizationSettings: "Open GitHub application settings",
    githubAuthorizationSettingsUrl: "https://github.com/settings/applications",
    githubAuthorizationSettingsFailed:
      "Could not open GitHub. Go to Settings → Applications → Authorized GitHub Apps.",
    cancelDisconnect: "Keep account",
    close: "Done",
    error: "Could not update the account connection.",
    loadError: "Could not read account connections.",
    formatError:
      "The browser sign-in address was blocked. Try connecting again.",
    githubWebhook: "Set up GitHub CI webhook",
    githubWebhookHint:
      "Show failed runs in Activity only. No GitHub account required.",
    githubWebhookOptions: "GitHub webhooks",
    tls: "Web sign-in uses the provider's secure browser page.",
  },
} as const;
