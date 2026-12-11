export const botCatalog = {
  title: "Connect an app",
  description:
    "Choose what this bot can use or what can send events to its Activity.",
  search: "Search connections",
  noResults: "No matching connections.",
  apps: "Apps",
  current: "App accounts",
  mixed: "Connect an account or set up an incoming webhook.",
  events: "Events",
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
      summary: "Receive a verified event in Activity",
      aliases: "relay trigger event incoming request custom hmac",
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
      "Read pull requests, checks and workflows in the selected repository. Active GitHub PR triggers can post review comments as Lynx if you have repository write access. No approval, merge or push.",
    officialGitHubUnavailable:
      "The official Lynx GitHub service is not configured. You can still connect a read-only GitHub App here.",
    officialConnectionCode: "Connection code",
    officialConnectionCodeHint:
      "Sign in on GitHub, then paste the connection code shown in your browser.",
    officialDisconnectHint:
      "Removes this GitHub account and its repository grants for every bot in this Lynx profile.",
    officialDisconnected:
      "The Lynx GitHub service ended this session and removed its repository grants.",
    officialDisconnectUnconfirmed:
      "The local account was removed. If you want to revoke GitHub access now, use GitHub’s application settings.",
    useOwnGitHubApp: "Use your own read-only GitHub App",
    useOfficialGitHub: "Use the official Lynx GitHub App",
    clientId: "GitHub App client ID",
    clientIdHint:
      "Use the public client ID of your installed GitHub App with Device Flow enabled. Do not enter a secret or access token.",
    githubAppGuide: "Set up a GitHub App",
    githubAppSteps: [
      "In GitHub Developer settings, register a GitHub App and enable Device Flow.",
      "Set repository Actions, Checks and Pull requests to read-only. Install the app only on the repositories you need.",
      "Copy the public Client ID (not the App ID or a secret) into the field above.",
    ],
    githubDocs: "Open GitHub’s setup guide",
    githubAppDocsUrl:
      "https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/registering-a-github-app",
    loadRepositories: "Load available repositories",
    repository: "Repository",
    selectRepository: "Choose a repository",
    repositoryHint: "This bot gets only the repository you grant.",
    onlyChat: "Read-only in direct bot chats.",
    noRepositories:
      "No repositories were returned. Install your GitHub App on the repository and check again.",
    otherSignIn: "Finish or cancel the other account sign-in first.",
    retry: "Retry loading accounts",
    copied: "Copied",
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
    copyError: "Could not copy the code. Select and copy it manually.",
    formatError:
      "The browser sign-in address was blocked. Try connecting again.",
    githubWebhook: "Set up GitHub CI webhook",
    githubWebhookHint:
      "Receive failed workflow events without linking an account.",
    code: "Verification code",
    copyCode: "Copy verification code",
    tls: "Web sign-in uses the provider's secure browser page.",
  },
} as const;
