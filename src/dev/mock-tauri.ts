/**
 * In-memory stand-in for the Rust backend, so the interface can be opened in a
 * plain browser (`?mock=full` or `?mock=empty`). Development only: main.tsx
 * imports it behind `import.meta.env.DEV`, so it never reaches a release build.
 */
import { webglBudget } from "@/terminal/terminal-renderer";
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";

import type {
  AgentStatus,
  AppConfig,
  AvatarKind,
  ActivityRun,
  BotDetail,
  BotWorkItem,
  BotModelCatalog,
  BotProfile,
  BotSetup,
  BotSummary,
  ChannelSummary,
  ChatGptStatus,
  ChatMessage,
  RunningCommand,
  ThreadSummary,
  ConfigSnapshot,
  ConnectionAction,
  ConnectionKind,
  ConnectionView,
  Folder,
  HarnessId,
  MergeState,
  NewBot,
  NewChannel,
  NewTeamMember,
  PlanUsage,
  Repo,
  TaskState,
  TeamMember as TeamMemberRecord,
  TeamNote,
  TeamNoteLink,
  TeamSnapshot,
  TeamRoleProfile,
  RoleEdit,
  TerminalInfo,
  HeldTrigger,
  TriggerRequest,
  TriggerRunView,
  TriggerSource,
  TriggerView,
  TriggerView_Serialize,
  TurnRecord,
  UpdateStatus,
  WorkerRow,
  WorktreeInfo,
} from "@/bindings";
import {
  TEAM_AUTH_WORKTREE,
  TEAM_DOCS_MEMBERS,
  TEAM_MEMBERS,
  TEAM_PAIRS,
  TEAM_ROOT_ID,
  type TeamMember as MockTeamMember,
} from "@/team/team-fixtures";
import { AGENT_PRESETS_FIXTURE } from "@/dev/agent-presets-fixture";
import { createMockBrowserRegistry } from "@/dev/mock-browser-registry";
import { allowsPrFilters, eventOptions } from "@/bots/triggers/trigger-model";
import { lastPreviewMessage, previewText } from "@/bots/bot-message-preview";
import { canOrchestrate } from "@/team/team-hierarchy";
import { isValidConnection, pairKey, type TeamPair } from "@/team/team-pairs";
import type { ChatItem } from "@/chat/chat-transcript";

type Args = Record<string, unknown>;

const ESC = "\x1b[";
const dim = (text: string) => `${ESC}2m${text}${ESC}0m`;
const green = (text: string) => `${ESC}32m${text}${ESC}0m`;
const orange = (text: string) => `${ESC}38;5;215m${text}${ESC}0m`;
const bold = (text: string) => `${ESC}1m${text}${ESC}0m`;

const AGENT_TRANSCRIPT = [
  `${orange("●")} ${bold("Reading")} src-tauri/src/terminal/terminal_session.rs`,
  `${orange("●")} ${bold("Reading")} src-tauri/src/terminal/terminal_manager.rs`,
  "",
  "  The reader thread and the waiter thread share `SessionShared`, so the",
  "  exit notice waits for the reader to drain before it is sent.",
  "",
  `${orange("●")} ${bold("Edit")} src-tauri/src/terminal/terminal_session.rs`,
  `  ${green("+ let survivors: Vec<i32> = groups.iter().copied().filter(|g| group_exists(*g)).collect();")}`,
  `  ${dim("- if SessionShared::lock(&shared.exit).is_none() {")}`,
  "",
  `${orange("●")} ${bold("Bash")}(cargo test)`,
  `  ${dim("running 66 tests")}`,
  `  ${green("test result: ok. 66 passed; 0 failed")}`,
  "",
  "The foreground group is now killed even when the shell exits on SIGHUP.",
  "",
  ...Array.from(
    { length: 70 },
    (_, i) =>
      `${dim(`line ${String(i + 1).padStart(2, "0")}`)} filler output to fill every row of the terminal`,
  ),
  `${orange("●")} last line must be fully visible`,
].join("\r\n");

const SHELL_TRANSCRIPT = [
  // \ue0a0 branch, \uf07c folder, \ue0b0 powerline arrow: Nerd Font glyphs.
  `${ESC}44;30m \uf07c ~/lynx-ide ${ESC}0m${ESC}34m\ue0b0${ESC}0m ${green("\ue0a0 feat/auth")} ${orange("\uf113")}`,
  `${green("dev@host")} ${dim("~/lynx-ide")} $ git status -sb`,
  "## feat/auth",
  " M src/workspace/Sidebar.tsx",
  "?? src/dev/mock-tauri.ts",
  `${green("dev@host")} ${dim("~/lynx-ide")} $ `,
].join("\r\n");

/** About a megabyte of coloured lines, as a long agent session leaves behind. Development only. */
function perfTranscript(index: number): string {
  const lines: string[] = [];
  for (let line = 0; line < 10_000; line++) {
    lines.push(
      `\x1b[3${(index + line) % 7}m agent ${index} line ${line}\x1b[0m ${"lorem ipsum dolor sit amet ".repeat(3)}\r\n`,
    );
  }
  return lines.join("");
}

function worktree(
  repoPath: string,
  name: string,
  branch: string,
  baseRef: string | null,
  isMain = false,
): WorktreeInfo {
  return {
    path: isMain ? repoPath : `${repoPath}-worktrees/${name}`,
    name: isMain ? (repoPath.split("/").at(-1) ?? name) : name,
    branch,
    head: "9f2c1a7b8d",
    baseRef,
    isMain,
    locked: false,
    prunable: false,
  };
}

/** The seeded SSH host of the full mock, and its checkout paths on that host. */
const MOCK_HOST_ID = "11111111-1111-4111-8111-111111111111";
const MOCK_HOST_LABEL = "Build PC";
// Team validates the opaque checkout UUID in remote worktree keys.
const MOCK_WEB_APP = "22222222-2222-4222-8222-222222222222";
const MOCK_WEB_PREVIEW = "33333333-3333-4333-8333-333333333333";

function seedRepos(): {
  repos: Repo[];
  worktrees: Record<string, WorktreeInfo[]>;
} {
  const repos: Repo[] = [
    {
      id: "r1",
      name: "lynx-ide",
      path: "/home/dev/lynx-ide",
      folderId: null,
      linkedRootId: null,
      missing: false,
    },
    {
      id: "r2",
      name: "api-server",
      path: "/home/dev/api-server",
      folderId: "f-client",
      linkedRootId: null,
      missing: false,
    },
    {
      id: "r-remote",
      name: "web-app",
      path: `lynx-ssh://${MOCK_WEB_APP}`,
      folderId: null,
      linkedRootId: null,
      missing: false,
    },
  ];
  return {
    repos,
    worktrees: {
      r1: [
        worktree(repos[0].path, "lynx-ide", "main", null, true),
        worktree(repos[0].path, "feat-auth", "feat/auth", "origin/main"),
        worktree(repos[0].path, "fix-pty", "fix/pty", "origin/main"),
      ],
      r2: [
        worktree(repos[1].path, "api-server", "main", null, true),
        worktree(repos[1].path, "refactor-db", "refactor-db", "origin/main"),
        worktree(repos[1].path, "docs-readme", "docs/readme", "origin/main"),
        worktree(
          repos[1].path,
          "very-long",
          "feature/very-long-branch-name-that-must-truncate-cleanly-123",
          "origin/release",
        ),
      ],
      "r-remote": [
        {
          path: `lynx-ssh://${MOCK_WEB_APP}`,
          name: "web-app",
          branch: "main",
          head: "9f2c1a7b8d",
          baseRef: null,
          isMain: true,
          locked: false,
          prunable: false,
          destination: {
            hostId: MOCK_HOST_ID,
            label: MOCK_HOST_LABEL,
            path: "/home/dev/web-app",
          },
        },
        {
          path: `lynx-ssh://${MOCK_WEB_PREVIEW}`,
          name: "feat-preview",
          branch: "feat/preview",
          head: "9f2c1a7b8d",
          baseRef: "main",
          isMain: false,
          locked: false,
          prunable: false,
          destination: {
            hostId: MOCK_HOST_ID,
            label: MOCK_HOST_LABEL,
            path: "/home/dev/web-app-feat",
          },
        },
      ],
    },
  };
}

type MockEntry = {
  name: string;
  kind: "directory" | "file";
  symlink?: boolean;
  ignored?: boolean;
};

const dir = (name: string, ignored = false): MockEntry => ({
  name,
  kind: "directory",
  ignored,
});
const file = (name: string, ignored = false): MockEntry => ({
  name,
  kind: "file",
  ignored,
});

/** The same sample project under every worktree, keyed by folder. */
const MOCK_FILES: Record<string, MockEntry[]> = {
  "": [
    dir(".github"),
    dir(".vscode"),
    dir("docs"),
    dir("node_modules", true),
    dir("src"),
    dir("src-tauri"),
    dir("empty-folder"),
    file(".env.local"),
    file(".gitignore"),
    file(".prettierrc.json"),
    file("bundle.zip"),
    file("Cargo.lock"),
    file("Cargo.toml"),
    file("debug.log", true),
    file("Dockerfile"),
    file("LICENSE"),
    file("logo.png"),
    file("Makefile"),
    file("notes.pdf"),
    file("package.json"),
    file("bun.lock"),
    file("README.md"),
    file("run.sh"),
    file("tsconfig.json"),
    file("vite.config.ts"),
    file("a file with spaces.md"),
    file("data.sqlite"),
    file("track.mp3"),
    file("Procfile"),
    { name: "link-to-src", kind: "directory", symlink: true },
  ],
  ".github": [dir("workflows")],
  ".vscode": [file("settings.json")],
  ".github/workflows": [file("ci.yml")],
  docs: [file("architecture.md"), file("setup.md")],
  node_modules: [dir("react", true), dir("vite", true)],
  src: [dir("ui"), file("App.tsx"), file("main.tsx"), file("index.css")],
  "src/ui": [file("Button.tsx"), file("Dialog.tsx")],
  "src-tauri": [dir("src"), file("Cargo.toml")],
  "src-tauri/src": [file("lib.rs"), file("main.rs")],
  "empty-folder": [],
  "link-to-src": [file("App.tsx")],
};

/** What the sample files contain; every other file is a short line of text. */
const MOCK_CONTENT: Record<string, string> = {
  "src/App.tsx": `import { Button } from "./ui/Button";

// The sample app of the mock backend.
export function App() {
  const count = 3;
  return <Button label={"Clicked " + count} />;
}
`,
  "package.json": `{\n  "name": "sample",\n  "version": "1.0.0"\n}\n`,
  "README.md": "# Sample\n\nA project for the mock backend.\n",
};
const MOCK_BINARY = new Set([
  "bundle.zip",
  "data.sqlite",
  "track.mp3",
  "notes.pdf",
]);

/** What `git add` does to one mock file: its unstaged change moves into the index. */
function stageMockChange(path: string): void {
  const entry = MOCK_CHANGES.find((change) => change.path === path);
  if (entry?.unstaged) {
    entry.staged = entry.unstaged === "untracked" ? "added" : entry.unstaged;
    entry.unstaged = null;
  }
}

/** The conversation of the mock pull request #42: comments, reviews and one inline thread. */
const mockDiscussion = {
  comments: [
    {
      id: "IC_1",
      author: "ana",
      body: "Could we also cover the refresh path in a test?",
      createdAt: new Date(Date.now() - 3 * 3600 * 1000).toISOString(),
      url: "https://github.com/acme/app/pull/42#issuecomment-1",
    },
  ],
  reviews: [
    {
      author: "bruno",
      verdict: "changesRequested",
      body: "The token should be refreshed before the request, not after.",
      submittedAt: new Date(Date.now() - 2 * 3600 * 1000).toISOString(),
    },
  ],
  threads: [
    {
      id: "PRRT_mock1",
      path: "src/App.tsx",
      line: 12,
      resolved: false,
      outdated: false,
      comments: [
        {
          id: "C_1",
          author: "bruno",
          body: "Why is this call made twice?",
          createdAt: new Date(Date.now() - 2 * 3600 * 1000).toISOString(),
          url: "https://github.com/acme/app/pull/42#discussion_r1",
        },
      ],
    },
  ],
};

/** What GitHub holds for each mock pull request: an action on it changes what is read back. */
/** The plan limits the mock reports. The e2e replaces them through `__lynxMock.setPlanUsage`. */
let mockPlanUsage: PlanUsage[] = [
  {
    harness: "codex",
    plan: "free",
    state: "ready",
    reason: null,
    windows: [
      {
        kind: "monthly",
        minutes: 43_200,
        usedPercent: 0,
        // An hour past 29 days, so the countdown still reads "29d" a while after the page loads.
        resetsAt: Math.floor(Date.now() / 1000) + 29 * 86_400 + 3_600,
      },
    ],
    observedAt: Math.floor(Date.now() / 1000),
  },
];

const mockPrStates = new Map<
  number,
  { state: string; isDraft: boolean; autoMerge: boolean }
>([[42, { state: "open", isDraft: false, autoMerge: false }]]);

/** The result GitHub reports for the fixture pull request. */
let mockPrMergeState: MergeState = "unstable";

/** Pull requests created from the form during this session, by worktree. */
const createdPullRequests = new Map<
  string,
  { title: string; draft: boolean }
>();

/** Worktrees whose repository got a GitHub remote from the dialog during this session. */
const remoteCreated = new Set<string>();

/** Commits only the remote has, and whether they are old copies of commits rewritten here. */
let mockBehind = 0;
let mockRewritten = false;

const NOW_SECONDS = Math.floor(Date.now() / 1000);

/** The mock branch's commits, newest first. A commit adds one the remote lacks; a push sends them. */
const mockCommits = [
  {
    subject: "feat(auth): add the login form",
    author: "Ana Souza",
    ago: 3 * 3600,
    pushed: true,
  },
  {
    subject: "chore: bump dependencies",
    author: "Ana Souza",
    ago: 2 * 86400,
    pushed: true,
  },
  {
    subject: "docs(readme): describe the setup",
    author: "Bruno Lima",
    ago: 9 * 86400,
    pushed: true,
  },
];

interface MockLines {
  added: number;
  removed: number;
}

interface MockChange {
  path: string;
  originalPath: string | null;
  staged: string | null;
  unstaged: string | null;
  stagedLines: MockLines | null;
  unstagedLines: MockLines | null;
}

/** The changed files of every mock worktree, as `git status` would report them. */
let MOCK_CHANGES: MockChange[] = [
  {
    path: "README.md",
    originalPath: null,
    staged: "modified",
    unstaged: "modified",
    stagedLines: { added: 1, removed: 0 },
    unstagedLines: { added: 2, removed: 1 },
  },
  {
    path: "docs/setup.md",
    originalPath: null,
    staged: null,
    unstaged: "untracked",
    stagedLines: null,
    unstagedLines: { added: 12, removed: 0 },
  },
  {
    path: "package.json",
    originalPath: null,
    staged: "modified",
    unstaged: null,
    stagedLines: { added: 1, removed: 1 },
    unstagedLines: null,
  },
  {
    path: "src/App.tsx",
    originalPath: null,
    staged: null,
    unstaged: "modified",
    stagedLines: null,
    unstagedLines: { added: 3, removed: 1 },
  },
  {
    path: "src/ui/Button.tsx",
    originalPath: "src/ui/Btn.tsx",
    staged: "renamed",
    unstaged: null,
    stagedLines: null,
    unstagedLines: null,
  },
  {
    path: "src/ui/Legacy.tsx",
    originalPath: null,
    staged: null,
    unstaged: "deleted",
    stagedLines: null,
    unstagedLines: { added: 0, removed: 8 },
  },
];

let mockChangesVersion = 0;

/** The changed files as the backend sends them: a new version each time something may have changed. */
function nextMockChanges(worktreePath: string, git = false) {
  return {
    worktreePath,
    version: ++mockChangesVersion,
    files: structuredClone(MOCK_CHANGES),
    git,
  };
}

function publishMockChanges(worktreePath: string, git = false): void {
  void emit("worktree-changes-changed", nextMockChanges(worktreePath, git));
}
/** What HEAD holds for the files above that exist there. */
const MOCK_ORIGINAL: Record<string, string> = {
  "README.md": "# Sample\n\nA project.\n",
  "package.json": `{\n  "name": "sample"\n}\n`,
  "src/App.tsx": `import { Button } from "./ui/Button";\n\nexport function App() {\n  return <Button label="Click" />;\n}\n`,
  "src/ui/Btn.tsx": "export const Btn = 1;\n",
  "src/ui/Legacy.tsx": "export const legacy = true;\n",
};

const DEFAULT_CONFIG: AppConfig = {
  terminal: {
    fontFamily: null,
    fontSize: 13,
    shell: null,
    scrollback: 5000,
    copyOnSelect: false,
    ptyDaemon: false,
    bell: "visual",
    macOptionIsMeta: false,
    closeOnExit: false,
    confirmClose: false,
    colorScheme: "default",
    textColorScheme: null,
  },
  worktrees: { directory: null },
  agents: { launchMode: "manual", launchArguments: {} },
  notifications: { onDone: true, onNeedsYou: true, onUpdate: true },
  updates: { checkAutomatically: true },
  performance: { enabled: false },
  bots: {
    chatgpt: { enabled: false },
    decider: { enabled: false },
    memory: { capture: true },
    lynx: { enabled: true },
  },
  browser: {
    agentAccess: "full",
    allowedSites: [],
    agentEvaluate: false,
    agentUpload: false,
    agentDownload: false,
  },
  usage: {
    visible: true,
    providers: ["claude", "codex"],
    showNames: true,
    display: "used",
    layout: "compact",
    warnAt: 75,
    criticalAt: 90,
  },
  git: {
    commitMessageAgent: "auto",
    commitMessageStyle: "conventional",
    commitMessageInstructions: null,
  },
  orchestration: { enabled: false },
};

const MOCK_ROCKET = JSON.stringify({
  version: 1,
  id: "rocket",
  name: "Rocket",
  body: {
    path: "M50 9C66 18 74 34 74 52V66L86 78V88L70 82H30L14 88V78L26 66V52C26 34 34 18 50 9Z",
  },
  eyes: { x: 50, y: 48, spacing: 16, scale: 1.1 },
});
const mockLooks = {
  shape: new Map<string, string>(),
  mood: new Map<string, string>(),
  color: new Map<string, string>(),
};
const MOCK_MOOD = JSON.stringify({
  version: 1,
  id: "smug",
  name: "Smug",
  arc: 0.2,
  slit: 0.6,
  openLeft: 0.8,
  openRight: 0.8,
  gazeX: 0.5,
  gazeY: -0.3,
  tilt: -9,
  turn: 0.2,
  lift: -1,
  flat: -0.04,
});

/** The same rules as the Rust validation, close enough for the interface to react to them. */
function configIssue(config: AppConfig): string | null {
  const { terminal, worktrees } = config;
  if (terminal.fontSize < 8 || terminal.fontSize > 32) {
    return "terminal.fontSize: must be between 8 and 32";
  }
  if (terminal.scrollback > 100000)
    return "terminal.scrollback: must be at most 100000";
  if (terminal.fontFamily && /[;{}]/.test(terminal.fontFamily)) {
    return "terminal.fontFamily: use a comma-separated list of font names, like in CSS";
  }
  const directory = worktrees.directory;
  if (directory && !directory.startsWith("/") && !directory.startsWith("~")) {
    return "worktrees.directory: must be an absolute path, or start with ~";
  }
  return null;
}

/** A 1x1 PNG: the picture each mock tab gets, so the list has something to show. */
const MOCK_PICTURE =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/** A big workspace for `e2e/perf-bench.mjs`: many repos, and one folder with thousands of files. */
function seedBenchmark(seeded: ReturnType<typeof seedRepos>): void {
  for (let i = 3; i <= 40; i++) {
    const repo: Repo = {
      id: `r${i}`,
      name: `service-${i}`,
      path: `/home/dev/service-${i}`,
      folderId: null,
      linkedRootId: null,
      missing: false,
    };
    seeded.repos.push(repo);
    seeded.worktrees[repo.id] = [
      worktree(repo.path, repo.name, "main", null, true),
      ...[1, 2, 3].map((n) =>
        worktree(repo.path, `task-${n}`, `task/${n}`, "origin/main"),
      ),
    ];
  }
  MOCK_FILES[""].push(dir("big"));
  MOCK_FILES["big"] = Array.from({ length: 5000 }, (_, i) =>
    file(`module-${String(i).padStart(4, "0")}.ts`),
  );
}

export function installMockTauri(scenario: string): void {
  // `restore` is the full mock plus a session that was open when the app quit.
  const triggerFixture = scenario === "triggers";
  const githubUnavailable = scenario === "github-unavailable";
  const githubAccounts = scenario === "github-accounts";
  const full =
    scenario === "full" ||
    scenario === "restore" ||
    scenario === "linked" ||
    githubUnavailable ||
    githubAccounts ||
    triggerFixture;
  const seeded =
    scenario === "empty" ? { repos: [], worktrees: {} } : seedRepos();
  if (scenario === "bench") seedBenchmark(seeded);
  // One SSH host with two checkouts, so the Remote view and the worktree
  // previews have something to show without a real host.
  const mockRemoteHosts = full
    ? [
        {
          id: MOCK_HOST_ID,
          label: MOCK_HOST_LABEL,
          alias: "build-pc",
          serverDirectory: null,
          status: "connected",
          connectionDetail: null,
        },
      ]
    : [];
  const mockRemoteCheckouts = full
    ? [
        {
          id: MOCK_WEB_APP,
          hostId: MOCK_HOST_ID,
          checkout: {
            path: "/home/dev/web-app",
            gitCommonDir: "/home/dev/web-app/.git",
            gitIdentity: "mock-main",
            branch: "main",
            head: "9f2c1a7b8d",
          },
          linkedRepoId: null,
          scopeId: null,
          displayName: "web-app",
        },
        {
          id: MOCK_WEB_PREVIEW,
          hostId: MOCK_HOST_ID,
          checkout: {
            path: "/home/dev/web-app-feat",
            gitCommonDir: "/home/dev/web-app/.git",
            gitIdentity: "mock-main",
            branch: "feat/preview",
            head: "9f2c1a7b8d",
          },
          linkedRepoId: null,
          scopeId: null,
          displayName: "feat-preview",
        },
      ]
    : [];
  const mockRemotePreviews = new Map<
    string,
    {
      id: string;
      hostId: string;
      remotePort: number;
      localPort: number;
      url: string;
      state: string;
      detail: null;
    }
  >();
  let mockPreviewSeq = 0;
  const mockStartPreview = (hostId: string, remotePort: number) => {
    for (const preview of mockRemotePreviews.values()) {
      if (preview.hostId === hostId && preview.remotePort === remotePort) {
        return preview;
      }
    }
    mockPreviewSeq += 1;
    const localPort = 15000 + mockPreviewSeq;
    const preview = {
      id: `mock-preview-${mockPreviewSeq}`,
      hostId,
      remotePort,
      localPort,
      url: `http://127.0.0.1:${localPort}/`,
      state: "ready",
      detail: null,
    };
    mockRemotePreviews.set(preview.id, preview);
    return preview;
  };
  let configSnapshot: ConfigSnapshot = {
    config: structuredClone(DEFAULT_CONFIG),
    defaults: structuredClone(DEFAULT_CONFIG),
    issues:
      scenario === "broken"
        ? [
            {
              key: "",
              message: "not valid JSON: expected value at line 1 column 15",
            },
          ]
        : [],
    path: "/home/dev/.lynx/config.json",
    fileExists: scenario === "broken",
    fileBroken: scenario === "broken",
  };
  const worktreeFiles = new Map<string, Record<string, MockEntry[]>>();
  function filesFor(worktree: string) {
    let files = worktreeFiles.get(worktree);
    if (!files) {
      files = structuredClone(MOCK_FILES);
      worktreeFiles.set(worktree, files);
    }
    return files;
  }
  const fileContents = new Map<string, { content: string; hash: string }>();
  let writeCounter = 0;
  // The ChatGPT sign-in in miniature: the browser step is skipped, and the answer comes a moment later.
  // The bots in miniature: the list starts empty, as a new install does, and makes are kept here. The full
  // mock has one bot, the Team's Lead in the docs team.
  let mockBots: BotSummary[] = full
    ? [
        {
          id: "lead",
          name: "Lead",
          color: "indigo",
          face: null,
          provider: "claude",
          model: "sonnet",
          team: null,
        },
      ]
    : [];
  // `&lynx` adds the bot that comes with the app.
  if (full && new URLSearchParams(window.location.search).has("lynx"))
    mockBots.unshift({
      id: "lynx-builtin",
      name: "Lynx",
      color: "amber",
      face: {
        shape: "lynx",
        color: "orange",
        mood: null,
        eyes: null,
        kept: null,
      },
      provider: "claude",
      model: null,
      team: null,
      builtin: true,
    });
  // `&private` adds a second bot and what the two wrote to each other, stopped at the limit.
  const privateChat =
    full && new URLSearchParams(window.location.search).has("private");
  const privateItems = (session: string): ChatItem[] | null => {
    if (!privateChat) return null;
    const mark = (bot: string, peer: string, sent: boolean): ChatItem => ({
      kind: "private",
      bot,
      peer,
      sent,
    });
    if (session === "channel:dm.lead.scout")
      return [
        { kind: "speaker", bot: "lead" },
        { kind: "assistant", text: "Can you check which tests cover auth?" },
        { kind: "speaker", bot: "scout" },
        { kind: "assistant", text: "`auth.test.ts`, 12 cases. All pass." },
      ];
    if (session.startsWith("bot:lead:"))
      return [
        { kind: "user", text: "Ask Scout about the auth tests." },
        mark("lead", "scout", true),
        { kind: "assistant", text: "Scout says the 12 auth tests pass." },
      ];
    if (session.startsWith("bot:scout:")) return [mark("scout", "lead", false)];
    return null;
  };
  if (githubAccounts || privateChat)
    mockBots.push({
      id: "scout",
      name: "Scout",
      color: "teal",
      face: null,
      provider: "claude",
      model: "sonnet",
      team: null,
    });
  let mockChannels: ChannelSummary[] = [];
  // The instructions and the conversation of each mock bot, by id, as the backend keeps them.
  const mockInstructions = new Map<string, string>();
  const mockTitles = new Map<string, string | null>();
  const mockMemories = new Map<string, string>();
  // A conversation is kept by its thread's id.
  const mockConversations = new Map<string, ChatMessage[]>();
  // Each thread's unfinished turns, as the backend keeps them, and the threads whose answer is being written.
  /** What waits for each chat, and which ones are answering; the backend owns both in the app. */
  const mockChatQueue = new Map<string, (Args & { id: number })[]>();
  const mockChatBusy = new Set<string>();
  let mockChatQueued = 0;
  const mockTurns = new Map<string, TurnRecord[]>();
  const mockImageBytes = new Map<string, string>();
  const mockAnswering = new Set<string>();
  const threadKeyOf = (args: Args) =>
    `${String(args.id)}:${String(args.thread)}`;
  // Announced after the current step, so a turn that starts is read once its question is in the conversation,
  // as the backend announces it after saving the question.
  const announceTurns = (args: Args) =>
    setTimeout(() => {
      void emit("bot-turns-changed", {
        thread: `bot:${String(args.id)}:${String(args.thread)}`,
      });
    }, 0);
  // Takes a turn out of its thread's list once its answer is in the conversation.
  const finishTurn = (args: Args, turn: string) => {
    const key = threadKeyOf(args);
    mockTurns.set(
      key,
      (mockTurns.get(key) ?? []).filter(
        (record) => record.question.id !== turn,
      ),
    );
    announceTurns(args);
  };
  const mockThreads = new Map<string, ThreadSummary[]>();
  // The bots writing a slow reply, and the ones the person asked to stop.
  const mockSlow = new Set<string>();
  const mockStopRequested = new Set<string>();
  const newMockThread = (): ThreadSummary => {
    const now = Math.floor(Date.now() / 1000);
    return {
      id: crypto.randomUUID().replaceAll("-", ""),
      title: "",
      createdAt: now,
      updatedAt: now,
    };
  };
  const threadsOfMockBot = (bot: string): ThreadSummary[] => {
    let list = mockThreads.get(bot);
    if (!list) {
      list = [{ ...newMockThread(), main: true }];
      mockThreads.set(bot, list);
    }
    return list;
  };
  const mockDefaultProjects = new Map<string, string>();
  const mockGrants = new Map<string, { id: string; name: string }[]>();
  let mockJevKey = false;
  const mockCommands = new Map<string, string[]>();
  const mockBotWorkers = new Map<string, WorkerRow[]>();
  const mockRunning = new Map<string, RunningCommand[]>();
  const mockActivity = new Map<string, ActivityRun[]>();
  const mockSkills = new Map<
    string,
    { name: string; description: string; enabled: boolean }[]
  >();
  const mockMcp = new Map<
    string,
    { name: string; kind: "command" | "url"; target: string }[]
  >();
  // Each bot’s approval rules by server.
  const mockMcpRules = new Map<
    string,
    Map<string, { mode: "none" | "all" | "tools"; tools: string[] }>
  >();
  const mcpRulesOf = (bot: string) =>
    (mockMcp.get(bot) ?? []).map((server) => {
      const rule = mockMcpRules.get(bot)?.get(server.name);
      return {
        server: server.name,
        mode: rule?.mode ?? ("none" as const),
        tools: [...(rule?.tools ?? [])],
      };
    });
  type DemoApp = "github" | "linear" | "sentry";
  const demoAccounts = new Map<string, { provider: DemoApp; label: string }>();
  type DemoGrant = { id: string; label: string; canComment: boolean };
  const demoAssignments = new Map<string, Map<string, DemoGrant[]>>();
  const demoFlows = new Map<
    string,
    {
      bot: string;
      provider: DemoApp;
      id: string;
      url: string;
      needsConnectionCode: boolean;
      retryAfterSecs: number;
    }
  >();
  const demoRepo = { id: "4:12", label: "demo/checkout" };
  const demoRepositories = [
    demoRepo,
    { id: "4:13", label: "demo/design-system" },
    { id: "4:14", label: "demo/platform-api" },
    { id: "4:15", label: "demo/storefront" },
  ];
  const demoGitHubCode = "lynx-demo-connection-code".padEnd(43, "0");
  const demoCatalog = (bot: string) => ({
    accounts: Array.from(demoAccounts, ([id, account]) => ({
      ...account,
      id,
      assigned: demoAssignments.get(bot)?.has(id) ?? false,
      officialGithub: account.provider === "github",
      repository: demoAssignments.get(bot)?.get(id)?.[0]?.label ?? null,
      grants: demoAssignments.get(bot)?.get(id) ?? [],
      usedBy:
        bot === ""
          ? mockBots
              .filter((bot) => demoAssignments.get(bot.id)?.has(id))
              .map((bot) => bot.name)
          : [],
    })),
    prompt:
      Array.from(demoFlows.values()).find((flow) => flow.bot === bot) ?? null,
    repositories: [] as (typeof demoRepo)[],
    officialGithubReady: !githubUnavailable,
    remoteRevoked: false,
  });
  const demoTriggerRows = new Map<string, TriggerView[]>();
  const demoTriggerRuns = new Map<string, TriggerRunView[]>();
  const mockHeldTriggers: HeldTrigger[] = [];
  const demoConnectionRows = new Map<string, ConnectionView[]>();
  const demoWebhookGrants = new Map<string, string>();
  const demoConnectionViews = (bot: string) =>
    (demoConnectionRows.get(bot) ?? []).map((row) => {
      const pinned = demoWebhookGrants.get(row.id);
      const hasGrant =
        !pinned ||
        demoAssignments
          .get(bot)
          ?.get("fixture-account-github")
          ?.some((grant) => grant.id === pinned);
      const source = !row.shared
        ? row
        : [...demoConnectionRows.values()]
            .flat()
            .find((source) => !source.shared && source.url === row.url);
      return {
        ...row,
        enabled: !!(source?.enabled && hasGrant),
        tested: !!source?.tested,
        ...(hasGrant ? {} : { needsRepositoryAccess: true }),
      };
    });

  const demoLocalConnection = (
    id: string,
    kind: ConnectionKind,
    repo: string,
    enabled: boolean,
  ): ConnectionView => ({
    id,
    kind,
    repo,
    enabled,
    tested: enabled,
    relay: "",
    localUrl: `http://127.0.0.1:47180/hooks/${id}`,
    url: `http://127.0.0.1:47180/hooks/${id}`,
    recent: [],
  });
  const demoSources = (bot: string): TriggerSource[] =>
    (demoConnectionRows.get(bot) ?? []).flatMap((row): TriggerSource[] => {
      if (row.kind === "github") return [];
      return [
        {
          id: row.id,
          kind: row.kind === "githubEvents" ? "githubEvents" : "generic",
          label: row.repo || "Signed webhook",
          active: row.enabled,
        },
      ];
    });
  if (triggerFixture) {
    demoConnectionRows.set("lead", [
      demoLocalConnection(
        "fixture-events",
        "githubEvents",
        "demo/checkout",
        true,
      ),
      demoLocalConnection("fixture-inbound", "generic", "", false),
      demoLocalConnection("fixture-ci", "github", "demo/notice-only", true),
    ]);
    mockSkills.set("lead", [
      {
        name: "ci-summary",
        description: "Explain failed checks.",
        enabled: true,
      },
      { name: "draft-skill", description: "Not enabled.", enabled: false },
    ]);
    const thread = newMockThread();
    thread.title = "Previous workflow";
    threadsOfMockBot("lead").push(thread);
    const at = Math.floor(Date.now() / 1000);
    demoTriggerRows.set("lead", [
      {
        id: "fixture-history-trigger",
        enabled: false,
        config: {
          name: "Previous workflow summary",
          sourceId: "fixture-events",
          events: ["github.workflow_run.failed"],
          targetBranch: null,
          label: null,
          ignoreDrafts: false,
          instructions: "Summarize the failed workflow.",
          skill: null,
          allowPublish: false,
          checkProfile: null,
        },
      },
    ]);
    mockHeldTriggers.push({
      id: "fixture-held",
      bot: "lead",
      name: "Review outside pull requests",
      repository: "demo/checkout",
      sender: "outsider",
      at,
    });
    demoTriggerRuns.set("lead", [
      {
        id: "fixture-completed",
        triggerId: "fixture-history-trigger",
        event: "github.workflow_run.failed",
        status: "succeeded",
        at,
        detail: null,
        conversation: `bot:lead:${thread.id}`,
      },
    ]);
  }
  let chatGptStatus: ChatGptStatus = {
    phase: "signedOut",
    email: null,
    detail: null,
  };
  const botModelCatalogs = new Map<
    string,
    { catalog: BotModelCatalog; delayMs: number }
  >();
  const sampleBotModels: Record<string, BotModelCatalog["models"]> = {
    claude: [
      {
        id: "sonnet",
        name: "Claude Sonnet",
        description: "Balanced assistant",
        efforts: [],
      },
      { id: "haiku", name: "Claude Haiku", description: null, efforts: [] },
    ],
    chatgpt: [
      {
        id: "demo-codex",
        name: "Codex (test catalog)",
        description: null,
        efforts: [],
      },
      {
        id: "demo-chatgpt",
        name: "ChatGPT (test catalog)",
        description: null,
        efforts: [],
      },
    ],
  };
  async function finishMockSignIn() {
    await new Promise((resolve) => setTimeout(resolve, 1200));
    chatGptStatus = {
      phase: "signedIn",
      email: "dev@example.com",
      detail: null,
    };
    void emit("chat-gpt-auth-changed", { status: chatGptStatus });
  }
  // The update flow in miniature: a check finds 0.1.1, and an install reports its download.
  let updateStatus: UpdateStatus = {
    currentVersion: "0.1.0",
    checkedAt: null,
    phase: { kind: "idle" },
  };
  function publishUpdate(phase: UpdateStatus["phase"]): UpdateStatus {
    updateStatus = { ...updateStatus, phase };
    void emit("update-status-changed", {
      status: structuredClone(updateStatus),
    });
    return structuredClone(updateStatus);
  }
  async function checkMockUpdate(): Promise<UpdateStatus> {
    publishUpdate({ kind: "checking" });
    await new Promise((resolve) => setTimeout(resolve, 800));
    updateStatus = { ...updateStatus, checkedAt: new Date().toISOString() };
    return publishUpdate({
      kind: "available",
      version: "0.1.1",
      notes: "Faster terminal scrolling and fixes for the file explorer.",
      date: new Date().toISOString(),
    });
  }
  async function installMockUpdate(): Promise<UpdateStatus> {
    for (const percent of [25, 60, 100]) {
      publishUpdate({ kind: "downloading", version: "0.1.1", percent });
      await new Promise((resolve) => setTimeout(resolve, 400));
    }
    return publishUpdate({ kind: "readyToRestart", version: "0.1.1" });
  }
  const probe = {
    configFileOpened: false,
    revealed: null as string | null,
    performanceDelayMs: 0,
    performanceClipboardCopied: false,
    performanceObservations: [] as {
      kind: string;
      durationMs: number;
      ageMs: number;
    }[],
    performanceExportCancel: false,
    performanceExports: 0,
  };
  const repos: Repo[] = [...seeded.repos];
  const sidebarIcons = new Map<string, string>();
  // Work > Client X, with api-server inside Client X: the shape a real user would build.
  const folders: Folder[] =
    scenario === "empty"
      ? []
      : [
          {
            id: "f-work",
            name: "Work",
            parentId: null,
            collapsed: false,
            sourcePath: null,
            linkedRootId: null,
            missing: false,
          },
          {
            id: "f-client",
            name: "Client X",
            parentId: "f-work",
            collapsed: false,
            sourcePath: null,
            linkedRootId: null,
            missing: false,
          },
        ];
  let nextFolderId = 0;
  // Repos "cloned" into a linked folder show up on the next scan; a flag asks for one without a clone.
  const clonedIntoLinked: string[] = [];
  let linkedChanged = false;
  const descendantsOf = (id: string): Set<string> => {
    const ids = new Set([id]);
    let grew = true;
    while (grew) {
      grew = false;
      for (const folder of folders) {
        if (
          folder.parentId &&
          ids.has(folder.parentId) &&
          !ids.has(folder.id)
        ) {
          ids.add(folder.id);
          grew = true;
        }
      }
    }
    return ids;
  };
  const findFolder = (id: unknown) => {
    const folder = folders.find((f) => f.id === id);
    if (!folder)
      throw {
        kind: "folderNotFound",
        message: `folder not found: ${String(id)}`,
      };
    return folder;
  };
  const worktrees: Record<string, WorktreeInfo[]> = { ...seeded.worktrees };

  const invalidDepth = {
    kind: "folderDepth",
    message: "workspaces can contain only one level of groups",
  };
  const validateGroupParent = (id: string | null) => {
    if (id && findFolder(id).parentId) throw invalidDepth;
  };
  const validateProjectDestination = (id: string | null) => {
    if (!id) return;
    const folder = findFolder(id);
    if (folder.linkedRootId && folder.linkedRootId !== folder.id)
      throw {
        kind: "linkedFolder",
        message: "this group comes from a linked directory",
      };
    validateGroupParent(folder.parentId);
  };
  let nextRepoId = repos.length;
  const addMockRepo = (path: string, folderId: string | null = null): Repo => {
    const existing = repos.find((repo) => repo.path === path);
    if (existing) return existing;
    const repo: Repo = {
      id: `r${++nextRepoId}`,
      name: path.split("/").at(-1) ?? path,
      path,
      folderId,
      linkedRootId: null,
      missing: false,
    };
    repos.push(repo);
    worktrees[repo.id] = [worktree(path, repo.name, "main", null, true)];
    return repo;
  };

  // A linked folder as a scan of its directory finds it: a repo at the top and one inside a subfolder.
  const linkMockFolder = (folder: Folder, sourcePath: string) => {
    folder.sourcePath = sourcePath;
    folder.linkedRootId = folder.id;
    const clients: Folder = {
      id: `f${++nextFolderId}`,
      name: "clients",
      parentId: folder.id,
      collapsed: false,
      sourcePath: `${sourcePath}/clients`,
      linkedRootId: folder.id,
      missing: false,
    };
    folders.push(clients);
    const top = addMockRepo(`${sourcePath}/lynx`);
    top.folderId = folder.id;
    top.linkedRootId = folder.id;
    const inner = addMockRepo(`${sourcePath}/clients/acme`);
    inner.folderId = clients.id;
    inner.linkedRootId = folder.id;
  };

  // `linked` is the full mock plus a folder linked to a directory on disk, as a scan made it: its repos are there at once.
  if (scenario === "linked") {
    const code: Folder = {
      id: "f-code",
      name: "Code",
      parentId: null,
      collapsed: false,
      sourcePath: null,
      linkedRootId: null,
      missing: false,
    };
    folders.push(code);
    linkMockFolder(code, "/home/dev/code");
  }

  let nextSessionId = 0;
  // The login tests agent's session was open when the app quit, so it waits to be restored (`restore` only).
  const sessions: TerminalInfo[] =
    scenario === "restore"
      ? [
          {
            id: "ended-login-tests",
            worktreePath: TEAM_AUTH_WORKTREE,
            command: "claude",
            shell: "zsh",
            running: false,
            hibernated: false,
            exitCode: null,
            startedAt: Math.floor(Date.now() / 1000) - 1800,
            harness: "claude",
            agentStatus: null,
            restorable: true,
            title: "Login tests",
          },
        ]
      : [];
  type MockWindowClaim = {
    kind: "workspace" | "project" | "worktree" | "terminal" | "bot";
    id: string;
  };
  type MockWindowRecord = {
    label: string;
    number: number;
    parent: string | null;
    claims: MockWindowClaim[];
  };
  const mockWindowLabel = () => {
    try {
      const fromQuery = new URLSearchParams(window.location.search).get(
        "window",
      );
      if (fromQuery && (fromQuery === "main" || fromQuery.startsWith("work-")))
        return fromQuery;
    } catch {
      // No location outside the browser.
    }
    return "main";
  };
  let mockWindows: MockWindowRecord[] = [
    { label: "main", number: 1, parent: null, claims: [] },
  ];
  let nextMockWindowNumber = 2;
  const mockWorkLabel = (number: number) =>
    `work-00000000-0000-4000-8000-${String(number).padStart(12, "0")}`;
  const mockWindowSnapshot = () => {
    const label = mockWindowLabel();
    if (!mockWindows.some((win) => win.label === label)) {
      mockWindows = [
        ...mockWindows,
        {
          label,
          number: nextMockWindowNumber++,
          parent: "main",
          claims: [],
        },
      ];
    }
    return {
      label,
      windows: mockWindows.map((win) => ({
        label: win.label,
        number: win.number,
        claims: structuredClone(win.claims),
      })),
    };
  };
  const broadcastMockWindows = () => {
    void emit("lynx-windows-changed", mockWindowSnapshot());
  };
  const transcripts = new Map<string, string>();
  const seq = new Map<string, number>();

  // The program each agent's CLI runs as, which is how a typed command names its agent.
  const programs: Record<string, HarnessId> = {
    claude: "claude",
    codex: "codex",
    opencode: "opencode",
    omp: "omp",
  };
  // Which agent a typed command starts, as the backend decides it.
  function harnessOf(command: string | null) {
    const program = command?.trim().split(/\s+/)[0];
    return program ? (programs[program] ?? null) : null;
  }

  // Mirrors the backend's hook state per harness so the Agents settings can be exercised in dev.
  const hookStates: Record<string, "notInstalled" | "installed"> = {};
  const browserToolsOn = new Set<string>();
  // `?engine=missing` starts without the browser engine, to try the download.
  let engineInstalled =
    new URLSearchParams(window.location.search).get("engine") !== "missing";
  const engineStatus = () => ({
    state: engineInstalled ? "ready" : "missing",
    version: engineInstalled ? "154.0.34-p2" : null,
    path: "/home/dev/.lynx/engine/current/lynx-browser-host",
  });
  /** A download that reports a few steps, as the backend does. */
  async function installMockEngine() {
    const steps = [
      { phase: "downloading", received: 35_000_000, total: 139_000_000 },
      { phase: "downloading", received: 100_000_000, total: 139_000_000 },
      { phase: "verifying", received: 139_000_000, total: 139_000_000 },
      { phase: "unpacking", received: 0, total: 0 },
    ];
    for (const progress of steps) {
      void emit("browser-engine-progress", { progress });
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
    engineInstalled = true;
    return engineStatus();
  }
  let agentReleaseTimer: ReturnType<typeof setTimeout> | undefined;
  const mockBrowser = createMockBrowserRegistry({
    full,
    emit: (event, payload) => {
      void emit(event, payload);
    },
    ensureEngine: () => {
      if (!engineInstalled) {
        throw {
          kind: "browserEngineMissing",
          message: "the browser engine is not installed",
        };
      }
    },
    thumbnailPng: MOCK_PICTURE,
  });
  if (full) {
    const leadThread = threadsOfMockBot("lead")[0];
    if (leadThread) mockBrowser.bindBotThreadPage("lead", leadThread.id);
  }
  const hookFiles: Record<string, { path: string; events: string[] }> = {
    claude: {
      path: "/home/dev/.claude/settings.json",
      events: ["SessionStart", "UserPromptSubmit", "Stop"],
    },
    codex: {
      path: "/home/dev/.codex/hooks.json",
      events: ["SessionStart", "SessionEnd", "UserPromptSubmit", "Stop"],
    },
    opencode: {
      path: "/home/dev/.config/opencode/plugins/lynx-agent-status.js",
      events: ["session.created", "session.idle", "permission.asked"],
    },
    antigravity: {
      path: "/home/dev/.gemini/config/hooks.json",
      events: ["PreInvocation", "PreToolUse", "Stop"],
    },
    cursor: {
      path: "/home/dev/.cursor/hooks.json",
      events: ["beforeSubmitPrompt", "preToolUse", "stop"],
    },
    copilot: {
      path: "/home/dev/.copilot/hooks/lynx.json",
      events: ["SessionStart", "UserPromptSubmit", "Stop"],
    },
    grok: {
      path: "/home/dev/.grok/hooks/lynx-status.json",
      events: ["SessionStart", "UserPromptSubmit", "Stop"],
    },
    droid: {
      path: "/home/dev/.factory/settings.json",
      events: ["SessionStart", "UserPromptSubmit", "Stop"],
    },
    kiro: {
      path: "/home/dev/.kiro/agents",
      events: ["agentSpawn", "userPromptSubmit", "stop"],
    },
    qwen: {
      path: "/home/dev/.qwen/settings.json",
      events: ["SessionStart", "UserPromptSubmit", "Stop"],
    },
    pi: {
      path: "/home/dev/.pi/agent/extensions/lynx-agent-status.ts",
      events: ["session_start", "agent_start", "agent_end"],
    },
    omp: {
      path: "/home/dev/.omp/agent/extensions/lynx-agent-status.ts",
      events: ["session_start", "agent_start", "agent_end"],
    },
  };
  // Every agent Lynx lists, and the ones whose CLI this mock machine has on its PATH.
  const catalogHarnesses = ["claude", "codex", "opencode", "omp"] as const;
  // What the last "Fix with AI" wrote and typed, for the e2e to read.
  let lastAgentPrompt = "";
  let lastTerminalCommand: string | null = null;
  const onThisMachine = new Set(["claude", "codex", "omp"]);
  function hookStatusOf(harness: string) {
    const file = hookFiles[harness] ?? hookFiles.claude;
    return {
      state: hookStates[harness] ?? "notInstalled",
      configPath: file.path,
      events: file.events,
      detail: null,
    };
  }

  // What the app asked the system to show, for the e2e to read.
  interface MockNotification {
    title: string;
    body?: string;
  }
  const sentNotifications: MockNotification[] = [];
  // The notification plugin replaces the browser's Notification the same way inside the app.
  class MockSystemNotification {
    static permission: NotificationPermission = "granted";
    static requestPermission = () => Promise.resolve("granted" as const);
    constructor(title: string, options?: { body?: string }) {
      sentNotifications.push({ title, body: options?.body });
    }
  }
  Object.assign(window, { Notification: MockSystemNotification });

  // Output reaches the page the way the backend sends it: raw bytes through the attached channel.
  const outputChannels = new Map<string, { channel: number; index: number }>();
  function sendOutput(id: string, seq: number, data: string) {
    const target = outputChannels.get(id);
    if (!target) return;
    const text = new TextEncoder().encode(data);
    const frame = new Uint8Array(4 + text.length);
    new DataView(frame.buffer).setUint32(0, seq, true);
    frame.set(text, 4);
    const internals = (
      window as unknown as {
        __TAURI_INTERNALS__: { runCallback(id: number, data: unknown): void };
      }
    ).__TAURI_INTERNALS__;
    internals.runCallback(target.channel, {
      message: frame.buffer,
      index: target.index++,
    });
  }

  function addSession(
    path: string,
    command: string | null,
    running: boolean,
    text: string,
    startedSecondsAgo = 0,
    agentStatus: AgentStatus = "idle",
  ) {
    const id = `t${++nextSessionId}`;
    sessions.push({
      id,
      worktreePath: path,
      command,
      shell: "zsh",
      running,
      hibernated: false,
      exitCode: running ? null : 0,
      startedAt: Math.floor(Date.now() / 1000) - startedSecondsAgo,
      harness: harnessOf(command),
      agentStatus: harnessOf(command) && running ? agentStatus : null,
      restorable: false,
      title: null,
    });
    transcripts.set(id, text);
    seq.set(id, 1);
    return id;
  }

  if (scenario === "crowded") {
    // Four agents in one worktree, to show the collapsed badges and the "+X" count.
    for (const [command, secondsAgo] of [
      ["claude", 60],
      ["claude", 2 * 3600],
      ["codex", 2 * 86400],
    ] as const) {
      addSession(
        "/home/dev/lynx-ide-worktrees/fix-pty",
        command,
        true,
        AGENT_TRANSCRIPT,
        secondsAgo,
      );
    }
  }

  if (scenario === "bench") {
    // Every session keeps a mounted terminal, so each one listens to the output events.
    for (let i = 0; i < 12; i++) {
      addSession("/home/dev/lynx-ide-worktrees/feat-auth", null, true, "");
    }
  }

  if (scenario !== "empty") {
    addSession(
      "/home/dev/lynx-ide-worktrees/feat-auth",
      "claude",
      true,
      AGENT_TRANSCRIPT,
      5 * 60,
    );
    addSession(
      "/home/dev/lynx-ide-worktrees/feat-auth",
      null,
      true,
      SHELL_TRANSCRIPT,
    );
    // Codex waits for an answer, so its folder's summary shows the question mark too.
    addSession(
      "/home/dev/lynx-ide-worktrees/fix-pty",
      "codex",
      true,
      AGENT_TRANSCRIPT,
      3 * 3600,
      "needsYou",
    );
    addSession(
      "/home/dev/api-server-worktrees/refactor-db",
      "claude",
      false,
      AGENT_TRANSCRIPT,
      2 * 86400,
    );
  }

  // The team in miniature. Its rules are the screen's own (team-hierarchy, team-pairs), so the mock refuses what
  // the backend refuses; the messages are the backend's for the common refusals.
  let mockMembers: MockTeamMember[] = full
    ? structuredClone([...TEAM_MEMBERS, ...TEAM_DOCS_MEMBERS])
    : [];
  let mockPairs: TeamPair[] = full
    ? TEAM_PAIRS.map(([from, to]) => ({ from, to }))
    : [];
  /** As the backend: a session that starts with no member gets a loose one in its worktree, named as the screen names its agent. */
  const giveLooseMember = (session: TerminalInfo) => {
    const preset = AGENT_PRESETS_FIXTURE.find(
      (candidate) =>
        candidate.harness !== null && candidate.harness === session.harness,
    );
    mockMembers = [
      ...mockMembers,
      {
        ...freshMember(
          crypto.randomUUID(),
          worktreeOf(session.worktreePath),
          preset?.label ?? "Shell",
        ),
        kind: "agent",
        harness: session.harness,
        sessionId: session.id,
      } as MockTeamMember,
    ];
  };
  // The members whose branch is open: the seeded lead and docs bot, as the backend seeds a root orchestrator.
  const mockExpanded = new Set<string>(full ? [TEAM_ROOT_ID, "docs-lead"] : []);
  // Development only, for measuring the team's terminals (`?mock=full&perf=teamN`): N agents, each with a session
  // whose transcript is about a megabyte, the size a long agent session replays on attach. Extra agents are added to
  // the team under the lead when the team has fewer than N.
  const perfTeam = /^team(\d+)$/.exec(
    new URLSearchParams(window.location.search).get("perf") ?? "",
  );
  if (full && perfTeam) {
    const count = Number(perfTeam[1]);
    const template = mockMembers.find((member) => member.kind === "agent");
    while (
      template &&
      mockMembers.filter((member) => member.kind === "agent").length < count
    ) {
      const extra = mockMembers.length;
      mockMembers = [
        ...mockMembers,
        {
          ...structuredClone(template),
          id: `perf-${extra}`,
          role: `Worker ${extra}`,
          parentId: TEAM_ROOT_ID,
          orchestrator: false,
          sessionId: null,
        },
      ];
    }
    mockMembers
      .filter((member) => member.kind === "agent")
      .slice(0, count)
      .forEach((member, index) => {
        member.sessionId = addSession(
          member.worktree,
          "claude",
          true,
          perfTranscript(index),
          600,
        );
      });
  }
  const teamError = (
    kind: "teamNotFound" | "teamInvalid" | "teamRefused",
    message: string,
  ) => ({ kind, message });
  const ROLE_MESSAGE = "the role needs 1 to 40 characters";
  const TEXT_MESSAGE =
    "the task and the done-when line need up to 2000 characters";
  const cleanText = (
    value: unknown,
    min: number,
    max: number,
    message: string,
  ) => {
    const text = String(value).trim();
    if (text.length < min || text.length > max) {
      throw teamError("teamInvalid", message);
    }
    return text;
  };
  const memberNamed = (id: string) => {
    const member = mockMembers.find((candidate) => candidate.id === id);
    if (!member) throw teamError("teamNotFound", `no member with id ${id}`);
    return member;
  };
  // Match the backend: an absolute directory or an opaque, canonical SSH identity.
  const worktreeOf = (value: unknown) => {
    const path = String(value);
    if (
      /^lynx-ssh:\/\/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(
        path,
      )
    )
      return path;
    if (!path.startsWith("/") || path.split("/").includes("..")) {
      throw teamError(
        "teamInvalid",
        "the worktree needs an absolute path with no .. steps",
      );
    }
    return path;
  };
  // A member the mock makes starts with nothing live, as the screen's own defaults.
  const freshMember = (id: string, worktree: string, role: string) => ({
    id,
    worktree,
    role,
    status: "idle" as const,
    workerState: null,
    parentId: null as string | null,
    orchestrator: false,
    task: "",
    acceptance: "",
    taskState: null as TaskState | null,
    dependsOn: [] as string[],
    executionWorktree: null as string | null,
    sessionId: null as string | null,
    activity: { text: "", at: 0 },
    branch: null as string | null,
    added: 0,
    removed: 0,
    waitingOn: null as string | null,
    note: null as string | null,
    question: null as string | null,
    output: [] as string[],
  });
  // The sessions seeded before the team was built each have a member of their own, as the backend would have made.
  if (full) {
    for (const session of sessions) {
      if (
        !mockMembers.some(
          (m) => m.kind === "agent" && m.sessionId === session.id,
        )
      ) {
        giveLooseMember(session);
      }
    }
  }
  const recordOf = (member: MockTeamMember): TeamMemberRecord => ({
    id: member.id,
    worktree: member.worktree,
    kind: member.kind,
    role: member.role,
    harness: member.kind === "agent" ? member.harness : null,
    botId: member.kind === "bot" ? member.botId : null,
    parentId: member.parentId,
    orchestrator: member.orchestrator,
    task: member.task,
    acceptance: member.acceptance,
    taskState: null,
    dependsOn: [],
    executionWorktree: null,
    dispatchState: null,
    sessionId: member.kind === "agent" ? member.sessionId : null,
    expanded: mockExpanded.has(member.id),
    // The mock has no orchestration, so no member is a worker.
    workerState: null,
    // The mock's simulated activity stands in for messages, so no member has one here.
    lastMessage:
      member.id === "reviewer"
        ? {
            id: DEMO_REPORT_ID,
            kind: "done",
            body: "Revisei o guia.",
            createdAt: 1_700,
          }
        : null,
  });
  // Sample data: the reviewer's last report has changes kept with it; the channel workers and the questions show each
  // state the screens draw.
  const DEMO_REPORT_ID = "demo-report";
  const DEMO_PROGRESS = [
    { memberId: "builder", role: "Builder", state: "running" },
    { memberId: "researcher", role: "Researcher", state: "needsYou" },
    { memberId: "tester", role: "Tester", state: "turnEnded" },
    { memberId: "reviewer", role: "Reviewer", state: "done" },
  ];
  const DEMO_CHANGES = {
    startedAt: 1_690,
    endedAt: 1_700,
    shared: false,
    truncated: false,
    files: [
      { path: "src/login.ts", originalPath: null, kind: "modified" },
      { path: "src/new-form.tsx", originalPath: null, kind: "added" },
      { path: "docs/old.md", originalPath: null, kind: "deleted" },
      { path: "src/done.ts", originalPath: null, kind: "committed" },
    ],
  };
  const demoQuery = (
    id: string,
    asker: string,
    target: string,
    state: string,
    answer: string | null,
  ) => ({
    id,
    worktree: "/work/auth",
    askerId: asker,
    targetId: target,
    state,
    question: "Posso fechar?",
    answer,
    reportAsked: state === "endedWithoutAnswer",
    createdAt: 1_690,
    answeredAt: answer ? 1_695 : null,
  });
  const DEMO_QUERIES = [
    {
      query: demoQuery("q-1", "builder", "reviewer", "waiting", null),
      display: "waiting",
    },
    {
      query: demoQuery("q-2", "builder", "researcher", "waiting", null),
      display: "needsYou",
    },
    {
      query: demoQuery("q-3", "tester", "builder", "answered", "Pode fechar."),
      display: "answered",
    },
    {
      query: demoQuery("q-4", "reviewer", "tester", "endedWithoutAnswer", null),
      display: "endedWithoutAnswer",
    },
  ];
  // The notes and their links, kept as the backend keeps them: a link stays in its worktree and goes with its note.
  type MockRoleProfile = TeamRoleProfile & { target: string | null };
  const mockRoleProfiles = new Map<string, MockRoleProfile>();
  if (githubAccounts) {
    mockRoleProfiles.set("legacy-tester", {
      id: "legacy-tester",
      name: "legacy-tester",
      scope: "worktree",
      instructions:
        "Review the repo’s test conventions before reporting findings.",
      revision: "portable-1",
      editVersion: "portable-1",
      target: TEAM_AUTH_WORKTREE,
    });
  }
  const saveMockRole = (
    edit: RoleEdit,
    previous: MockRoleProfile | undefined,
    project: string | null,
  ): MockRoleProfile => {
    if (edit.kind === "update" && previous?.editVersion !== edit.expected)
      throw teamError(
        "teamRefused",
        "The role changed. Reopen it before saving.",
      );
    const scope =
      previous?.scope ?? (edit.kind === "create" ? edit.scope : "global");
    const target = previous?.target ?? (scope === "project" ? project : null);
    const name =
      previous?.scope === "worktree" ? previous.name : edit.name.trim();
    const id = previous?.id ?? "role:" + crypto.randomUUID();
    if (
      scope !== "worktree" &&
      [...mockRoleProfiles.values()].some(
        (role) =>
          role.id !== id &&
          role.scope === scope &&
          role.target === target &&
          role.name.toLowerCase() === name.toLowerCase(),
      )
    ) {
      throw teamError(
        "teamRefused",
        "A role with that name in this scope already exists.",
      );
    }
    const revision =
      previous?.instructions === edit.instructions
        ? previous.revision
        : crypto.randomUUID();
    const updated = {
      id,
      scope,
      target,
      name,
      instructions: edit.instructions,
      revision,
      editVersion: scope === "worktree" ? revision : crypto.randomUUID(),
    };
    mockRoleProfiles.set(id, updated);
    return updated;
  };
  const mockRoleChoices = new Map<string, { id: string; revision: string }>();
  let mockNotes: TeamNote[] = [];
  let mockNoteLinks: TeamNoteLink[] = [];
  const teamSnapshot = (): TeamSnapshot => ({
    members: mockMembers.map(recordOf),
    notes: mockNotes.map((note) => ({ ...note })),
    pairs: mockPairs.map(({ from, to }) => ({
      a: from < to ? from : to,
      b: from < to ? to : from,
    })),
    noteLinks: mockNoteLinks.map((link) => ({ ...link })),
  });
  // Throws the refusal when `parentId` cannot orchestrate `child`, which must be in `members`.
  const checkParent = (
    members: MockTeamMember[],
    child: MockTeamMember,
    parentId: string,
  ) => {
    if (canOrchestrate(members, parentId, child.id)) return;
    if (child.kind === "bot") {
      throw teamError(
        "teamRefused",
        "a bot only orchestrates, so it is never under an orchestrator",
      );
    }
    const parent = members.find((member) => member.id === parentId);
    if (!parent)
      throw teamError("teamNotFound", `no member with id ${parentId}`);
    if (parent.id === child.id) {
      throw teamError(
        "teamRefused",
        "a member cannot be its own orchestrator or pair with itself",
      );
    }
    if (parent.worktree !== child.worktree) {
      throw teamError(
        "teamRefused",
        "members of different worktrees cannot be linked or answer to each other",
      );
    }
    if (!parent.orchestrator) {
      throw teamError(
        "teamRefused",
        "only an orchestrator can have members under it",
      );
    }
    throw teamError(
      "teamRefused",
      "an orchestrator cannot answer to one of its own members",
    );
  };
  // Throws the refusal when two members may not talk.
  const checkLink = (a: string, b: string) => {
    if (isValidConnection({ source: a, target: b }, mockMembers, mockPairs)) {
      return;
    }
    const first = memberNamed(a);
    const second = memberNamed(b);
    if (a === b) {
      throw teamError(
        "teamRefused",
        "a member cannot be its own orchestrator or pair with itself",
      );
    }
    if (first.worktree !== second.worktree) {
      throw teamError(
        "teamRefused",
        "members of different worktrees cannot be linked or answer to each other",
      );
    }
    if (
      mockPairs.some((pair) => pairKey(pair.from, pair.to) === pairKey(a, b))
    ) {
      throw teamError("teamRefused", "these two members already talk");
    }
    if (first.parentId === b || second.parentId === a) {
      throw teamError(
        "teamRefused",
        "an orchestrator and its member already talk through the tree",
      );
    }
    throw teamError("teamRefused", "two bots do not talk to each other");
  };
  const teamChanged = () => {
    void emit("team-changed", {});
    return null;
  };

  let performanceCapture = { active: false, generation: 0, hasData: false };
  const stopPerformanceIfDisabled = () => {
    if (!configSnapshot.config.performance.enabled && performanceCapture.active)
      performanceCapture = { ...performanceCapture, active: false };
  };

  // Named, so a command can answer through another one (the queue's sends answer as bots_chat does).
  mockIPC(
    async function mockCommand(
      command: string,
      payload?: unknown,
    ): Promise<unknown> {
      const args = (payload ?? {}) as Args;
      const delay = (ms: number) =>
        new Promise((resolve) => setTimeout(resolve, ms));

      if (command === "chat_models")
        return (
          args.agent === "codex"
            ? ["GPT-5.6 Codex", "GPT-5.5"]
            : args.agent === "claude"
              ? ["Opus 5.6", "Sonnet 5.6", "Sonnet 4.6", "Haiku 5.5"]
              : [
                  "opencode/Big Pickle",
                  "opencode-go/GLM 5.3",
                  "opencode-go/Sonnet 5.6",
                ]
        ).map((entry) => {
          const name = entry.slice(entry.indexOf("/") + 1);
          return {
            id: entry.toLowerCase().replaceAll(" ", "-"),
            name,
            description: null,
            efforts: ["low", "medium", "high"],
          };
        });

      // Two workers of a conversation: one finishes, the other stays at it.
      const mockWorkers = (parent: string) => {
        const start = (id: string, role: string, task: string) =>
          void emit("chat-worker-started", {
            parent,
            session: id,
            member: role,
            role,
            agent: "claude",
            worktree: "/home/dev/lynx-ide",
            model: "haiku",
            text: task,
            at: Date.now(),
          });
        const tell = (id: string, event: Record<string, unknown>) =>
          void emit("chat-session-event", { session: id, event });
        const step = (id: string, call: string, title: string) =>
          tell(id, {
            type: "tool",
            id: call,
            title,
            kind: "read",
            status: "completed",
            diffs: [],
          });
        setTimeout(() => {
          start("worker-1", "scout", "List the files in the repository");
          start("worker-2", "reviewer", "Review the auth tests");
          step("worker-1", "a", "Glob **/*");
          step("worker-2", "b", "Read auth.test.ts");
          step("worker-2", "c", "Run bun test");
          tell("worker-1", {
            type: "message",
            text: "142 files in 12 folders.",
          });
          tell("worker-1", { type: "turnEnded", stopReason: "end_turn" });
          // A bot's worker waits for the person, so the Inbox has something of its own.
          if (parent.startsWith("bot:"))
            tell("worker-2", {
              type: "permission",
              id: 901,
              tool: {
                id: "w",
                title: "Bash: bun run e2e",
                kind: "execute",
                status: "pending",
                diffs: [],
              },
              choices: [
                { id: "allow", name: "Allow once", kind: "allow_once" },
                { id: "reject", name: "Reject", kind: "reject_once" },
              ],
            });
        }, 80);
      };

      // Saved conversations live in localStorage, so a reload shows them as a restart would.
      const savedChats = () =>
        JSON.parse(localStorage.getItem("lynx.mock.chats") ?? "[]") as {
          id: string;
          items: string;
          startedAt: number;
        }[];
      const keepChats = (chats: unknown) =>
        localStorage.setItem("lynx.mock.chats", JSON.stringify(chats));
      if (command === "chat_pick_attachments")
        return { images: [], files: ["src/App.tsx"] };
      if (command === "chat_clipboard_image") return null;
      if (command === "chat_list")
        return savedChats()
          .filter((chat) => !chat.id.startsWith("channel:"))
          .map((chat) => ({
            updatedAt: chat.startedAt,
            ...chat,
            items: undefined,
          }));
      // The mock keeps whole conversations, so one page holds everything.
      if (command === "chat_history")
        return {
          items:
            JSON.stringify(privateItems(String(args.session))) !== "null"
              ? JSON.stringify(privateItems(String(args.session)))
              : (savedChats().find((chat) => chat.id === args.session)?.items ??
                "[]"),
          before: null,
        };
      if (command === "chat_close")
        keepChats(savedChats().filter((c) => c.id !== args.session));
      if (command === "chat_archive") {
        keepChats(
          savedChats().map((c) =>
            c.id === args.session ? { ...c, archived: args.archived } : c,
          ),
        );
        return null;
      }
      if (command.startsWith("chat_")) {
        const session = String(args.session);
        const waiting = () =>
          (mockChatQueue.get(session) ?? []).map((entry) => ({
            id: entry.id,
            text: entry.text,
            images: entry.images,
          }));
        const announce = (sent: unknown) =>
          void emit("chat-queue-event", { session, queue: waiting(), sent });
        const say = (event: Record<string, unknown>) => {
          void emit("chat-session-event", { session, event });
          if (event.type !== "turnEnded") return;
          mockChatBusy.delete(session);
          const [next, ...rest] = mockChatQueue.get(session) ?? [];
          if (!next) return;
          mockChatQueue.set(session, rest);
          setTimeout(() => void mockCommand("chat_send", next));
        };
        if (command === "chat_unqueue") {
          mockChatQueue.set(
            session,
            (mockChatQueue.get(session) ?? []).filter(
              (entry) => entry.id !== args.message,
            ),
          );
          announce(null);
          return null;
        }
        const tool = {
          id: "edit-1",
          title: "hello.txt",
          kind: "edit",
          status: "pending",
          diffs: [{ path: "hello.txt", oldText: null, newText: "hi" }],
        };
        if (command === "chat_send") {
          if (mockChatBusy.has(session)) {
            mockChatQueue.set(session, [
              ...(mockChatQueue.get(session) ?? []),
              { ...args, id: ++mockChatQueued },
            ]);
            announce(null);
            return null;
          }
          mockChatBusy.add(session);
          const [kind, bot, thread] = session.split(":");
          if (kind === "bot") {
            const found = threadsOfMockBot(bot!).find((t) => t.id === thread);
            if (found) {
              found.title ||= String(args.text).split("\n")[0]!;
              found.updatedAt = Math.floor(Date.now() / 1000);
            }
          }
          announce({ text: args.text, images: args.images ?? [] });
          const known = savedChats().find((c) => c.id === session);
          const at = Date.now();
          keepChats([
            ...savedChats().filter((c) => c.id !== session),
            {
              id: session,
              worktree: String(args.worktree),
              agent: String(args.agent),
              title: String(args.text).split("\n")[0],
              startedAt: Math.floor(at / 1000),
              ...(args.choice as object),
              ...known,
              updatedAt: Math.floor(at / 1000),
              archived: false,
              items: JSON.stringify([
                ...(JSON.parse(known?.items ?? "[]") as object[]),
                {
                  kind: "user",
                  text: args.text,
                  ...((args.images as unknown[])?.length && {
                    images: args.images,
                  }),
                },
                { kind: "turn", startedAt: at, endedAt: at },
              ]),
            },
          ]);
          // Each member answers in turn, named over what it says.
          if (kind === "channel") {
            const members =
              mockChannels.find((channel) => channel.id === bot)?.members ?? [];
            setTimeout(async () => {
              for (const member of mockBots.filter((one) =>
                members.includes(one.id),
              )) {
                say({ type: "speaker", bot: member.id });
                say({ type: "message", text: `Oi, sou ${member.name}.` });
                await delay(60);
              }
              say({ type: "turnEnded", stopReason: "end_turn" });
            }, 50);
            return null;
          }
          // A bot's turn with what only a bot's screen draws.
          if (kind === "bot" && String(args.text).startsWith("pieces")) {
            const asked = {
              id: `ask-${Date.now()}`,
              author: "bot",
              text: "I need it to follow the pull request.",
              at: Math.floor(Date.now() / 1000),
              request: {
                kind: "commands",
                items: ["gh pr *"],
                state: "pending",
              },
            };
            mockConversations.set(thread!, [
              ...(mockConversations.get(thread!) ?? []),
              asked as never,
            ]);
            setTimeout(() => {
              void emit("chat-message-added", {
                thread: session,
                message: asked,
              });
              const step = (id: string, title: string) =>
                say({
                  type: "tool",
                  id,
                  title,
                  kind: null,
                  status: "completed",
                  diffs: [],
                });
              say({ type: "thought", text: "Private reasoning." });
              step("b1", "Bash: gh pr view 42 --repo zdearo/lynx");
              step("b2", "Bash: /opt/lynx --cli lynx_check '{}'");
              say({
                type: "message",
                text: "[lynx](lynx:project) has [#42](<lynx:pr/https://github.com/zdearo/lynx/pull/42>) open: CI [passed](lynx:status/ok) in [3 min](lynx:value), and [dev](lynx:worker) changed [src/main.ts](lynx:file).\n\n```lynx-progress\nWaiting for the review.\n```\n\n[Merge it](lynx:reply) [Wait](lynx:reply)",
              });
              say({
                type: "permission",
                id: 1,
                tool: {
                  id: "rm",
                  title: "Bash: rm -rf dist",
                  kind: null,
                  status: "pending",
                  diffs: [],
                },
                choices: [
                  { id: "once", name: "Allow once", kind: "allow_once" },
                  { id: "reject", name: "Reject", kind: "reject_once" },
                ],
              });
            }, 50);
            return null;
          }
          if (String(args.text).startsWith("weather")) {
            setTimeout(() => {
              mockChatBusy.delete(session);
              say({
                type: "message",
                text: 'Hot and clear.\n\n```lynx-ui\n{"root": "l", "elements": {"l": {"type": "LinkCards", "props": {"items": [{"title": "Highway traffic eases in the early afternoon", "url": "https://example.com/a", "image": "https://picsum.photos/seed/road/192/128", "source": "Example News", "summary": "The slowdown that reached 49 km in the morning is over."}, {"title": "Police reinforce patrols on stopped stretches", "url": "https://example.com/b"}]}, "children": []}}}\n```\n\n```lynx-widget\n<title>Weather in Araras</title><style>.c{padding:20px;border-radius:8px;background:linear-gradient(135deg,#7c3a10,var(--card) 70%)}.t{font-size:48px;font-weight:700}.d{display:flex;gap:8px;margin-top:14px}.d div{flex:1;background:var(--muted);border-radius:6px;padding:8px}small{color:var(--muted-foreground)}</style><div class=c><small>Araras, SP \u00b7 18:15</small><div style="display:flex;justify-content:space-between;align-items:center"><div class=t>30\u00b0</div><svg width=72 height=72 viewBox="0 0 72 72"><circle cx=36 cy=36 r=16 fill="#fbbf24"/><g stroke="#fbbf24" stroke-width=4 stroke-linecap=round><path d="M36 6v8M36 58v8M6 36h8M58 36h8M15 15l6 6M51 51l6 6M57 15l-6 6M21 51l-6 6"/></g></svg></div><small>Feels like 32\u00b0 \u00b7 humidity 53%</small><div class=d><div><small>Today</small><br>22\u00b0 / 34\u00b0</div><div><small>Tomorrow</small><br>23\u00b0 / 34\u00b0</div></div></div>\n```\n\n```lynx-ui\n{"root": "g", "elements": {"g": {"type": "Grid", "props": {"columns": 2}, "children": ["a", "b"]}, "a": {"type": "Stat", "props": {"label": "Rain", "value": "6%", "icon": "rain"}, "children": []}, "b": {"type": "Stat", "props": {"label": "Wind", "value": "9 km/h", "icon": "wind"}, "children": []}}}\n```',
              });
              say({ type: "turnEnded", reason: "end_turn" });
            }, 50);
            return null;
          }
          if (String(args.text).startsWith("fail")) {
            setTimeout(() => {
              mockChatBusy.delete(session);
              say({ type: "failed", message: "The agent is not logged in" });
            }, 50);
            return null;
          }
          if (String(args.text).startsWith("ask")) {
            setTimeout(() =>
              say({
                type: "question",
                id: 2,
                questions: [
                  {
                    question: "Which greeting?",
                    header: "Greeting",
                    multiple: false,
                    options: [
                      { label: "Hello", description: "Plain" },
                      { label: "Howdy", description: "Casual" },
                    ],
                  },
                ],
              }),
            );
            return null;
          }
          setTimeout(() => {
            say({
              type: "thought",
              text: "The file does not exist yet, so I will write it.",
            });
            say({
              type: "message",
              text: "I will create **hello.txt**.\n\n![The mockup](docs/mockup.png)",
            });
            say({ type: "tool", ...tool });
            const used = /^\/compact/.test(String(args.text))
              ? 24_000
              : 109_000;
            say({
              type: "usage",
              used,
              size: 200_000,
              cacheHit: 88,
              categories: [
                { name: "Messages", tokens: used - 21_000 },
                { name: "Skills", tokens: 9_900 },
                { name: "System tools", tokens: 7_500 },
                { name: "System prompt", tokens: 3_600 },
              ],
            });
            say({
              type: "tool",
              id: "edit",
              title: "Edit: src/main.ts",
              kind: "edit",
              status: "completed",
              diffs: [
                {
                  path: "src/main.ts",
                  oldText: "const name = 'lynx';\nstart(name);",
                  newText: "const name = 'Lynx';\nsetup();\nstart(name);",
                },
              ],
            });
            say({
              type: "tool",
              id: "shot",
              title: "Read: screenshot.png",
              kind: "read",
              status: "completed",
              diffs: [],
              images: [
                {
                  mime: "image/png",
                  data: "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEklEQVR4nGP4z8CAFWEXHbQSACj/P8Fu7N9hAAAAAElFTkSuQmCC",
                },
              ],
            });
            say({
              type: "permission",
              id: 1,
              tool,
              choices: [
                { id: "once", name: "Allow once", kind: "allow_once" },
                { id: "reject", name: "Reject", kind: "reject_once" },
              ],
            });
          }, 50);
          if (String(args.text).includes("worker")) mockWorkers(session);
        } else if (command === "chat_reply") {
          setTimeout(() => say({ type: "turnEnded", stopReason: "end_turn" }));
        } else if (command === "chat_answer" || command === "chat_cancel") {
          setTimeout(() => say({ type: "turnEnded", stopReason: "end_turn" }));
        }
        return null;
      }

      if (mockBrowser.handles(command)) {
        return mockBrowser.handle(command, args);
      }

      // Answers a send's turn, then the queued turns of its thread in order, while the thread is answering.
      // Each one answers as bots_chat does, and leaves the list once its answer is in the conversation.
      const answerQueue = async (first: Args): Promise<unknown> => {
        const key = threadKeyOf(first);
        mockAnswering.add(key);
        try {
          const reply = await mockCommand("bots_chat", first);
          finishTurn(first, String(first.turn));
          for (;;) {
            const next = (mockTurns.get(key) ?? []).find(
              (record) => record.state === "queued",
            );
            if (!next) return reply;
            next.state = "running";
            announceTurns(first);
            await mockCommand("bots_chat", {
              ...first,
              turn: next.question.id,
              text: next.question.text,
            });
            finishTurn(first, next.question.id);
          }
        } finally {
          mockAnswering.delete(key);
        }
      };

      switch (command) {
        case "performance_status":
          return performanceCapture;
        case "performance_set_active": {
          const active = Boolean(args.active);
          if (active && !configSnapshot.config.performance.enabled)
            throw "Enable performance capture in Settings first";
          if (performanceCapture.active === active) return performanceCapture;
          if (active) {
            const generation = performanceCapture.generation + 1;
            performanceCapture = { active, generation, hasData: false };
            probe.performanceDelayMs = 0;
            probe.performanceObservations = [];
            // The real backend collects a native sample soon after starting.
            setTimeout(() => {
              if (
                performanceCapture.active &&
                performanceCapture.generation === generation
              ) {
                performanceCapture = { ...performanceCapture, hasData: true };
              }
            }, 60);
          } else {
            performanceCapture = { ...performanceCapture, active };
          }
          return performanceCapture;
        }
        case "performance_live_connection":
          return configSnapshot.config.performance.enabled &&
            performanceCapture.active
            ? {
                url: "http://127.0.0.1:49163/v1/live",
                token: "test-performance-connection-token",
              }
            : null;
        case "performance_copy_live_connection":
          probe.performanceClipboardCopied =
            configSnapshot.config.performance.enabled &&
            performanceCapture.active &&
            args.generation === performanceCapture.generation;
          return probe.performanceClipboardCopied;
        case "performance_ui_delay":
          if (
            performanceCapture.active &&
            args.generation === performanceCapture.generation
          ) {
            probe.performanceDelayMs = Number(args.delayMs);
            performanceCapture = { ...performanceCapture, hasData: true };
          }
          return null;
        case "performance_ui_observations":
          if (
            performanceCapture.active &&
            args.generation === performanceCapture.generation &&
            Array.isArray(args.observations)
          ) {
            for (const item of args.observations) {
              probe.performanceObservations.push({
                kind: String(item.kind),
                durationMs: Number(item.durationMs),
                ageMs: Number(item.ageMs),
              });
            }
            performanceCapture = { ...performanceCapture, hasData: true };
          }
          return null;
        case "performance_export":
          if (!performanceCapture.hasData)
            throw "Collect a performance sample before exporting";
          if (probe.performanceExportCancel) {
            probe.performanceExportCancel = false;
            return false;
          }
          probe.performanceExports++;
          if (!performanceCapture.active) {
            performanceCapture = { ...performanceCapture, hasData: false };
          }
          return true;
        case "performance_discard":
          if (
            performanceCapture.active ||
            args.generation !== performanceCapture.generation
          ) {
            throw "Stop recording before discarding, or reload the current capture";
          }
          performanceCapture = { ...performanceCapture, hasData: false };
          return performanceCapture;
        case "list_directory": {
          const folder = String(args.relativePath);
          const entries = filesFor(String(args.worktreePath))[folder];
          if (!entries)
            throw { kind: "pathNotFound", message: `${folder} does not exist` };
          await delay(120);
          return {
            entries: entries.map((e) => ({
              name: e.name,
              kind: e.kind,
              symlink: e.symlink ?? false,
              ignored: e.ignored ?? false,
            })),
            truncated: false,
          };
        }
        case "search_worktree_files": {
          const files = filesFor(String(args.worktreePath));
          const directory = String(args.directory);
          const query = String(args.query).trim().toLowerCase();
          return Object.entries(files)
            .flatMap(([parent, entries]) =>
              entries
                .filter((e) => e.kind === "file")
                .map((entry) => ({
                  path: parent ? `${parent}/${entry.name}` : entry.name,
                  ignored: entry.ignored ?? false,
                })),
            )
            .filter(
              ({ path, ignored }) =>
                (!directory || path.startsWith(directory + "/")) &&
                (args.includeIgnored || !ignored) &&
                (args.includeHidden ||
                  !path.split("/").some((x) => x.startsWith("."))) &&
                path.toLowerCase().includes(query),
            )
            .slice(0, 250);
        }
        case "create_worktree_path":
        case "rename_worktree_file": {
          const worktree = String(args.worktreePath);
          const files = filesFor(worktree);
          const oldPath =
            command === "rename_worktree_file"
              ? String(args.relativePath)
              : null;
          const directory =
            oldPath === null
              ? String(args.directory)
              : oldPath.split("/").slice(0, -1).join("/");
          const name = String(args.name);
          const entries = files[directory];
          if (
            !entries ||
            !name ||
            name.includes("/") ||
            entries.some((entry) => entry.name === name)
          )
            throw { kind: "invalidPath", message: "The path is not available" };
          const path = directory ? `${directory}/${name}` : name;
          if (oldPath !== null) {
            const from = entries.find(
              (item) =>
                item.name === oldPath.split("/").at(-1) && item.kind === "file",
            );
            if (!from)
              throw {
                kind: "pathNotFound",
                message: "The file no longer exists",
              };
            from.name = name;
            const cached = fileContents.get(`${worktree}::${oldPath}`);
            const content = cached?.content ?? MOCK_CONTENT[oldPath] ?? "";
            fileContents.set(`${worktree}::${path}`, {
              content,
              hash: cached?.hash ?? `h-${content.length}`,
            });
          } else {
            entries.push(args.folder ? dir(name) : file(name));
            if (args.folder) files[path] = [];
            else
              fileContents.set(`${worktree}::${path}`, {
                content: "",
                hash: "h-0",
              });
          }
          return path;
        }
        case "delete_worktree_file": {
          const worktree = String(args.worktreePath);
          const path = String(args.relativePath);
          const parts = path.split("/");
          const name = parts.pop();
          const files = filesFor(worktree);
          const folder = parts.join("/");
          const entries = files[folder];
          const index =
            entries?.findIndex(
              (entry) =>
                entry.name === name && entry.kind === "file" && !entry.symlink,
            ) ?? -1;
          if (index < 0)
            throw {
              kind: "pathNotFound",
              message: "The file no longer exists",
            };
          entries.splice(index, 1);
          fileContents.delete(`${worktree}::${path}`);
          return null;
        }
        case "get_plan_usage": {
          await delay(60);
          // Mirrors the backend: nothing is read while the limits are off, and only the chosen plans are.
          const usage = configSnapshot.config.usage;
          if (!usage.visible) return [];
          return structuredClone(
            mockPlanUsage.filter((plan) =>
              usage.providers.includes(plan.harness),
            ),
          );
        }
        case "watch_worktree":
          // The mock backend can always watch; the e2e sends the events itself.
          if (args.worktreePath === null) return null;
          return nextMockChanges(String(args.worktreePath), true);
        case "refresh_changes":
          await delay(60);
          publishMockChanges(String(args.worktreePath));
          return null;
        case "stage_change":
          await delay(60);
          stageMockChange(String(args.relativePath));
          return null;
        case "discard_changes":
          await delay(60);
          // The unstaged change is gone; what was staged stays, and a file with nothing left leaves the list.
          MOCK_CHANGES = MOCK_CHANGES.flatMap((change) => {
            if (!(args.relativePaths as string[]).includes(change.path)) {
              return [change];
            }
            const rest = { ...change, unstaged: null };
            return rest.staged ? [rest] : [];
          });
          return null;
        case "stage_changes":
          await delay(60);
          for (const path of args.relativePaths as string[]) {
            stageMockChange(path);
          }
          return null;
        case "unstage_change": {
          const entry = MOCK_CHANGES.find(
            (change) => change.path === String(args.relativePath),
          );
          await delay(60);
          if (entry?.staged) {
            entry.unstaged =
              entry.staged === "added" ? "untracked" : entry.staged;
            entry.staged = null;
          }
          return null;
        }
        case "get_branch_sync": {
          await delay(40);
          const path = String(args.worktreePath);
          if (path.endsWith("fix-pty")) {
            return {
              branch: "fix/pty",
              upstream: null,
              ahead: 0,
              behind: 0,
              remote: remoteCreated.has(path) ? "origin" : null,
              rewritten: false,
            };
          }
          return {
            branch: "feat/auth",
            upstream: "origin/feat/auth",
            ahead: mockCommits.filter((commit) => !commit.pushed).length,
            behind: mockBehind,
            remote: "origin",
            rewritten: mockRewritten,
          };
        }
        case "fetch_remote":
          await delay(30);
          return null;
        case "pull_branch":
          await delay(150);
          mockBehind = 0;
          return null;
        case "force_push_branch":
          await delay(200);
          mockBehind = 0;
          mockRewritten = false;
          for (const commit of mockCommits) commit.pushed = true;
          return null;
        case "push_branch":
          await delay(200);
          mockBehind = 0;
          for (const commit of mockCommits) commit.pushed = true;
          return null;
        case "list_commit_files":
          await delay(40);
          return [
            {
              path: "src/App.tsx",
              originalPath: null,
              kind: "modified",
              lines: { added: 3, removed: 1 },
            },
            {
              path: "docs/notes.md",
              originalPath: null,
              kind: "added",
              lines: { added: 12, removed: 0 },
            },
          ];
        case "get_last_commit_message":
          await delay(30);
          return { summary: mockCommits[0].subject, description: "" };
        case "list_commits":
          await delay(40);
          return mockCommits.map((commit, index) => {
            const id = String(1000 + mockCommits.length - index);
            return {
              hash: `${id}`.padEnd(40, "a"),
              shortHash: id.slice(0, 7),
              subject: commit.subject,
              author: commit.author,
              timestamp: NOW_SECONDS - commit.ago,
              pushed: commit.pushed,
            };
          });
        case "get_pull_request_form":
          await delay(60);
          return {
            headBranch: "refactor/db-pool",
            headSha: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
            remote: "origin",
            bases: ["develop", "main"],
            defaultBase: "main",
            needsPush: true,
            suggestedTitle: "Refactor db pool",
          };
        case "draft_pull_request_text":
          await delay(200);
          return {
            title: "refactor(db): size the pool from the config",
            body: "Reads the pool size from the config instead of a constant.",
            agentLabel: "Claude Code",
          };
        case "create_pull_request": {
          await delay(300);
          const request = args.request as { title: string; draft: boolean };
          createdPullRequests.set(String(args.worktreePath), {
            title: request.title,
            draft: request.draft,
          });
          mockPrStates.set(77, {
            state: "open",
            isDraft: request.draft,
            autoMerge: false,
          });
          return { url: "https://github.com/acme/api/pull/77" };
        }
        case "get_check_log":
          await delay(80);
          return {
            text: "## Run tests\n$ cargo test\nerror: test failed, to rerun pass `--lib`",
            truncated: true,
          };
        case "get_github_account":
          await delay(60);
          return { login: "zdearo", organizations: ["acme"] };
        case "create_github_remote":
          await delay(300);
          remoteCreated.add(String(args.worktreePath));
          return null;
        case "get_pull_request": {
          await delay(120);
          const path = String(args.worktreePath);
          // The fix/pty worktree has no GitHub remote until the dialog creates one.
          if (path.endsWith("fix-pty") && !remoteCreated.has(path)) {
            throw { kind: "ghNoRemote", message: "no git remotes found" };
          }
          const created = createdPullRequests.get(path);
          if (created) {
            const held = mockPrStates.get(77) ?? {
              state: "open",
              isDraft: created.draft,
              autoMerge: false,
            };
            return {
              number: 77,
              title: created.title,
              url: "https://github.com/acme/api/pull/77",
              state: held.state,
              isDraft: held.isDraft,
              review: null,
              headBranch: "refactor/db-pool",
              headSha: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
              baseBranch: "main",
              mergeState: "clean",
              autoMerge: held.autoMerge,
              checks: [],
            };
          }
          // Only the feat/auth worktree has a pull request in the mock; the others have none.
          if (!path.endsWith("feat-auth")) return null;
          const held42 = mockPrStates.get(42);
          return {
            number: 42,
            title: "fix(auth): refresh the token before it expires",
            url: "https://github.com/acme/app/pull/42",
            state: held42?.state ?? "open",
            isDraft: held42?.isDraft ?? false,
            review: "reviewRequired",
            headBranch: "feat/auth",
            headSha: "5f2c1e0a9b8d7c6e5f4a3b2c1d0e9f8a7b6c5d4e",
            baseBranch: "main",
            mergeState: mockPrMergeState,
            autoMerge: held42?.autoMerge ?? false,
            checks: [
              {
                name: "CI / test",
                state: "failed",
                detailsUrl:
                  "https://github.com/acme/app/actions/runs/9/job/123",
              },
              { name: "CI / build", state: "pending", detailsUrl: null },
              { name: "CI / lint", state: "passed", detailsUrl: null },
              { name: "CI / docs", state: "skipped", detailsUrl: null },
            ],
          };
        }
        case "get_merge_methods":
          await delay(40);
          return ["squash", "merge"];
        case "run_pull_request_action": {
          await delay(150);
          const held = mockPrStates.get(Number(args.number));
          const action = args.action as {
            kind: string;
            auto?: boolean;
          };
          if (held) {
            if (action.kind === "merge") {
              if (action.auto) held.autoMerge = true;
              else held.state = "merged";
            } else if (action.kind === "close") held.state = "closed";
            else if (action.kind === "reopen") held.state = "open";
            else if (action.kind === "markReady") held.isDraft = false;
            else if (action.kind === "markDraft") held.isDraft = true;
          }
          return null;
        }
        case "get_pull_request_files":
          return {
            files: [
              {
                filename: "src/session.ts",
                status: "modified",
                additions: 1,
                deletions: 1,
                patch: "@@ -1 +1 @@\n-return null\n+return session",
              },
              {
                filename: "src/browser.png",
                status: "added",
                additions: 0,
                deletions: 0,
                patch: null,
              },
            ],
            nextPage: null,
          };
        case "get_pull_request_discussion":
          await delay(60);
          return structuredClone(mockDiscussion);
        case "comment_on_pull_request":
          await delay(100);
          mockDiscussion.comments.push({
            id: `IC_${mockDiscussion.comments.length + 1}`,
            author: "Dev User",
            body: String(args.body),
            createdAt: new Date().toISOString(),
            url: "https://github.com/acme/app/pull/42#issuecomment-2",
          });
          return null;
        case "reply_to_review_thread": {
          await delay(100);
          const thread = mockDiscussion.threads.find(
            (item) => item.id === args.threadId,
          );
          thread?.comments.push({
            id: `C_${(thread?.comments.length ?? 0) + 1}`,
            author: "Dev User",
            body: String(args.body),
            createdAt: new Date().toISOString(),
            url: "https://github.com/acme/app/pull/42#discussion_r2",
          });
          return null;
        }
        case "resolve_review_thread": {
          await delay(80);
          const thread = mockDiscussion.threads.find(
            (item) => item.id === args.threadId,
          );
          if (thread) thread.resolved = Boolean(args.resolved);
          return null;
        }
        case "open_link":
          await delay(40);
          return null;
        case "draft_commit_message":
          await delay(200);
          return {
            summary: "Update the Changes panel",
            description: "Describes the staged files.",
            agentLabel: "Claude Code",
          };
        case "commit_changes":
          await delay(120);
          // A summary that says so makes a pre-commit hook reject the commit.
          if (String(args.summary).includes("hook fails")) {
            throw {
              kind: "git",
              message: "pre-commit hook failed: eslint found 2 errors",
            };
          }
          if (args.amend) {
            const last = mockCommits[0];
            // The mock remote has the commit when it is pushed: only a yes lets it be rewritten.
            if (last.pushed && !args.allowPushed) {
              throw {
                kind: "changeRefused",
                message: "the last commit is already on the remote",
              };
            }
            // The remote still holds the old copy: the branch now reads as rewritten.
            if (last.pushed) {
              mockBehind = 1;
              mockRewritten = true;
            }
            last.subject = String(args.summary);
            last.pushed = false;
          } else {
            mockCommits.unshift({
              subject: String(args.summary),
              author: "Dev User",
              ago: 5,
              pushed: false,
            });
          }
          // What was staged is now in a commit: it leaves the list unless the working tree changed it again.
          MOCK_CHANGES = MOCK_CHANGES.flatMap((change) => {
            if (!change.staged) return [change];
            const rest = { ...change, staged: null };
            return rest.unstaged ? [rest] : [];
          });
          return null;
        case "read_file_diff": {
          const relative = String(args.relativePath);
          const change = MOCK_CHANGES.find((entry) => entry.path === relative);
          const key = `${args.worktreePath}::${relative}`;
          const original = MOCK_ORIGINAL[String(args.originalPath ?? relative)];
          await delay(60);
          const source = args.source as { kind: string; hash?: string };
          // An old commit: the same two small texts for every file, marked with the hash.
          if (source.kind === "commit") {
            return {
              original: `// before ${source.hash}\nconst value = 1;\n`,
              modified: `// after ${source.hash}\nconst value = 2;\n`,
            };
          }
          if (change?.unstaged === "deleted") {
            return { original: original ?? null, modified: null };
          }
          const stored = fileContents.get(key);
          const working =
            stored?.content ?? MOCK_CONTENT[relative] ?? `${relative}\n`;
          // The index sits between HEAD and the working tree: HEAD plus one staged line.
          const staged = `${original ?? ""}// staged line\n`;
          if (source.kind === "staged") {
            return { original: original ?? null, modified: staged };
          }
          if (source.kind === "unstaged") {
            return { original: staged, modified: working };
          }
          return { original: original ?? null, modified: working };
        }
        case "read_file": {
          const relative = String(args.relativePath);
          if (
            MOCK_CHANGES.some(
              (e) => e.path === relative && e.unstaged === "deleted",
            )
          ) {
            throw {
              kind: "pathNotFound",
              message: `${relative} does not exist`,
            };
          }
          if (MOCK_BINARY.has(relative)) {
            throw { kind: "binaryFile", message: `${relative} is not text` };
          }
          await delay(60);
          const stored = fileContents.get(`${args.worktreePath}::${relative}`);
          const content =
            stored?.content ?? MOCK_CONTENT[relative] ?? `${relative}\n`;
          return { content, hash: stored?.hash ?? `h-${content.length}` };
        }
        case "read_file_image":
          await delay(60);
          // A 1×1 transparent PNG.
          return {
            mime: "image/png",
            data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAfbLI3wAAAABJRU5ErkJggg==",
          };
        case "write_file": {
          const key = `${args.worktreePath}::${String(args.relativePath)}`;
          const stored = fileContents.get(key);
          if (
            args.expectedHash != null &&
            args.expectedHash !==
              (stored?.hash ??
                `h-${(MOCK_CONTENT[String(args.relativePath)] ?? `${String(args.relativePath)}\n`).length}`)
          ) {
            throw { kind: "fileChanged", message: "the file changed on disk" };
          }
          const content = String(args.content);
          const next = { content, hash: `w-${++writeCounter}` };
          fileContents.set(key, next);
          return next;
        }
        case "reveal_in_file_manager":
          probe.revealed = `${String(args.worktreePath)}::${String(args.relativePath)}`;
          return null;
        case "get_update_status":
          return structuredClone(updateStatus);
        case "check_for_updates":
          return await checkMockUpdate();
        case "install_update":
          return await installMockUpdate();
        case "restart_to_update":
          return null;
        case "list_shells":
          return ["/bin/bash", "/bin/zsh", "/usr/bin/fish"];
        case "get_config":
          return structuredClone(configSnapshot);
        case "team_snapshot":
          return teamSnapshot();
        case "team_add_member": {
          const input = args.member as NewTeamMember;
          // As the backend: a session belongs to one member at most.
          if (
            input.kind === "agent" &&
            input.sessionId &&
            mockMembers.some(
              (member) =>
                member.kind === "agent" && member.sessionId === input.sessionId,
            )
          ) {
            throw teamError(
              "teamRefused",
              "that terminal already belongs to a member of a team",
            );
          }
          const id = crypto.randomUUID();
          let added: MockTeamMember;
          if (input.kind === "agent") {
            const role = cleanText(input.role, 1, 40, ROLE_MESSAGE);
            const candidate: MockTeamMember = {
              ...freshMember(id, worktreeOf(input.worktree), role),
              kind: "agent",
              harness: input.harness,
              orchestrator: input.orchestrator,
              sessionId: input.sessionId,
            };
            // A member with no orchestrator keeps no task.
            let task = "";
            let acceptance = "";
            if (input.parentId !== null) {
              checkParent(
                [...mockMembers, candidate],
                candidate,
                input.parentId,
              );
              task = cleanText(input.task, 0, 2000, TEXT_MESSAGE);
              acceptance = cleanText(input.acceptance, 0, 2000, TEXT_MESSAGE);
            }
            added = {
              ...candidate,
              parentId: input.parentId,
              task,
              acceptance,
            };
          } else {
            const worktree = worktreeOf(input.worktree);
            if (!/^[a-z0-9-]+$/.test(input.botId)) {
              throw teamError("teamInvalid", "that is not a bot id");
            }
            // A bot joins a worktree's team once.
            if (
              mockMembers.some(
                (member) =>
                  member.worktree === worktree &&
                  member.kind === "bot" &&
                  member.botId === input.botId,
              )
            ) {
              throw teamError(
                "teamRefused",
                "that bot is already in this worktree's team",
              );
            }
            added = {
              ...freshMember(
                id,
                worktree,
                cleanText(input.role, 1, 40, ROLE_MESSAGE),
              ),
              kind: "bot",
              botId: input.botId,
              orchestrator: true,
            };
          }
          mockMembers = [...mockMembers, added];
          // A root orchestrator opens its branch; anything else starts closed.
          if (added.orchestrator && added.parentId === null) {
            mockExpanded.add(added.id);
          }
          teamChanged();
          return recordOf(added);
        }
        case "team_set_parent": {
          const member = memberNamed(String(args.memberId));
          const parentId =
            typeof args.parentId === "string" ? args.parentId : null;
          if (parentId === null) {
            member.parentId = null;
            member.task = "";
            member.acceptance = "";
          } else {
            checkParent(mockMembers, member, parentId);
            member.parentId = parentId;
            // Parent and child talk through the tree, so a line between them goes.
            mockPairs = mockPairs.filter(
              (pair) =>
                pairKey(pair.from, pair.to) !== pairKey(member.id, parentId),
            );
          }
          return teamChanged();
        }
        case "team_set_orchestrator": {
          const member = memberNamed(String(args.memberId));
          const on = Boolean(args.orchestrator);
          if (!on) {
            if (member.kind === "bot") {
              throw teamError(
                "teamRefused",
                "a bot only orchestrates, so it stays an orchestrator",
              );
            }
            if (mockMembers.some((other) => other.parentId === member.id)) {
              throw teamError(
                "teamRefused",
                "a member with members under it cannot stop being an orchestrator",
              );
            }
          }
          member.orchestrator = on;
          return teamChanged();
        }
        case "list_role_catalog":
        case "read_catalog_role":
        case "save_catalog_role": {
          const project = args.project == null ? null : String(args.project);
          const scope = project ? "project" : "global";
          const onlyScope = (role: MockRoleProfile) =>
            role.scope === scope && role.target === project;
          if (project && !repos.some(({ id }) => id === project)) {
            throw teamError(
              "teamRefused",
              "This project is no longer registered in Lynx.",
            );
          }
          if (command === "list_role_catalog") {
            return [...mockRoleProfiles.values()]
              .filter(onlyScope)
              .sort((a, b) => a.name.localeCompare(b.name))
              .map(({ id, name, scope }) => ({ id, name, scope }));
          }
          const scoped = (id: string) => {
            const role = mockRoleProfiles.get(id);
            if (!role || !onlyScope(role)) {
              throw teamError(
                "teamRefused",
                "This role isn't available in this scope.",
              );
            }
            return role;
          };
          if (command === "read_catalog_role") return scoped(String(args.id));
          const edit = args.edit as RoleEdit;
          if (edit.kind === "create" && edit.scope !== scope) {
            throw teamError(
              "teamRefused",
              "Use the scope selected in Settings.",
            );
          }
          return saveMockRole(
            edit,
            edit.kind === "update" ? scoped(edit.id) : undefined,
            project,
          );
        }
        case "team_role_profiles":
        case "team_read_role_profile":
        case "team_save_role_profile":
        case "team_use_role_profile": {
          const member = memberNamed(String(args.member));
          const project =
            Object.entries(worktrees).find(([, rows]) =>
              rows.some(({ path }) => path === member.worktree),
            )?.[0] ?? null;
          const visible = (role: TeamRoleProfile & { target: string | null }) =>
            role.scope === "global" ||
            (role.scope === "project" && role.target === project) ||
            (role.scope === "worktree" && role.target === member.worktree);
          const selected = mockRoleChoices.get(member.id);
          if (command === "team_role_profiles") {
            return {
              profiles: [...mockRoleProfiles.values()]
                .filter(visible)
                .sort((a, b) => a.name.localeCompare(b.name))
                .map(({ id, name, scope }) => ({ id, name, scope })),
              selected: selected?.id ?? null,
              approvedRevision: selected?.revision ?? null,
              projectAvailable: project !== null,
            };
          }
          const find = (id: string) => {
            const candidate = mockRoleProfiles.get(id);
            return candidate && visible(candidate) ? candidate : undefined;
          };
          const prior = find(String(args.id));
          if (command === "team_read_role_profile") {
            if (!prior)
              throw teamError(
                "teamRefused",
                "This role isn't available in this project.",
              );
            return prior;
          }
          if (command === "team_save_role_profile") {
            const edit = args.edit as RoleEdit;
            const previous = edit.kind === "update" ? find(edit.id) : undefined;
            return saveMockRole(edit, previous, project);
          }
          if (args.id == null) mockRoleChoices.delete(member.id);
          else if (prior && prior.revision === args.revision)
            mockRoleChoices.set(member.id, prior);
          else
            throw teamError(
              "teamRefused",
              "The role changed. Review the current instructions.",
            );
          return teamChanged();
        }
        case "team_set_role": {
          const member = memberNamed(String(args.memberId));
          if (member.kind === "bot") {
            throw teamError(
              "teamRefused",
              "a bot keeps its name as its role, so only agents take a new role",
            );
          }
          member.role = cleanText(args.role, 1, 40, ROLE_MESSAGE);
          return teamChanged();
        }
        case "team_set_task": {
          const member = memberNamed(String(args.memberId));
          if (member.parentId === null) {
            throw teamError(
              "teamRefused",
              "a member with no orchestrator has no task",
            );
          }
          const task = cleanText(args.task, 0, 2000, TEXT_MESSAGE);
          const acceptance = cleanText(args.acceptance, 0, 2000, TEXT_MESSAGE);
          member.task = task;
          member.acceptance = acceptance;
          return teamChanged();
        }
        case "team_dismiss_member": {
          const id = String(args.memberId);
          const dismissed = memberNamed(id);
          // The members it orchestrated answer to no one, and lose their task.
          for (const other of mockMembers) {
            if (other.parentId !== id) continue;
            other.parentId = null;
            other.task = "";
            other.acceptance = "";
          }
          mockMembers = mockMembers.filter((member) => member.id !== id);
          // As the backend: the member's session closes with it.
          if (dismissed.kind === "agent" && dismissed.sessionId) {
            const index = sessions.findIndex(
              (s) => s.id === dismissed.sessionId,
            );
            if (index >= 0) sessions.splice(index, 1);
          }
          mockPairs = mockPairs.filter(
            (pair) => pair.from !== id && pair.to !== id,
          );
          mockNoteLinks = mockNoteLinks.filter((link) => link.memberId !== id);
          teamChanged();
          // The session the member ran in, so the screen can close it.
          return dismissed.kind === "agent" ? dismissed.sessionId : null;
        }
        case "team_set_expanded": {
          const id = String(args.memberId);
          memberNamed(id);
          if (args.expanded) mockExpanded.add(id);
          else mockExpanded.delete(id);
          return teamChanged();
        }
        case "team_note_save": {
          const worktree = String(args.worktree);
          const name = String(args.name).trim();
          const content = String(args.content);
          const expected =
            args.expected === null || args.expected === undefined
              ? null
              : String(args.expected);
          if (name.length < 1 || name.length > 60 || content.length > 20000) {
            throw teamError(
              "teamInvalid",
              "a note name needs 1 to 60 characters and its text up to 20000",
            );
          }
          const current = mockNotes.find(
            (note) => note.worktree === worktree && note.name === name,
          );
          // A new note needs no note there yet; an edit needs the text the screen had. Otherwise nothing is written.
          if (
            expected === null
              ? current !== undefined
              : current?.body !== expected
          ) {
            return false;
          }
          if (current) current.body = content;
          else mockNotes = [...mockNotes, { worktree, name, body: content }];
          teamChanged();
          return true;
        }
        case "team_note_delete": {
          const worktree = String(args.worktree);
          const name = String(args.name).trim();
          const sameNote = (note: {
            worktree: string;
            note?: string;
            name?: string;
          }) => note.worktree === worktree && (note.name ?? note.note) === name;
          if (!mockNotes.some((note) => sameNote(note))) {
            throw teamError(
              "teamNotFound",
              `no note named ${name} in this team`,
            );
          }
          mockNotes = mockNotes.filter((note) => !sameNote(note));
          mockNoteLinks = mockNoteLinks.filter((link) => !sameNote(link));
          teamChanged();
          return null;
        }
        case "team_note_link":
        case "team_note_unlink": {
          const worktree = String(args.worktree);
          const name = String(args.name).trim();
          const memberId = String(args.memberId);
          const member = memberNamed(memberId);
          if (member.worktree !== worktree) {
            throw teamError(
              "teamRefused",
              "members of different worktrees cannot be linked or answer to each other",
            );
          }
          if (
            !mockNotes.some(
              (note) => note.worktree === worktree && note.name === name,
            )
          ) {
            throw teamError(
              "teamNotFound",
              `no note named ${name} in this team`,
            );
          }
          const isLink = (link: TeamNoteLink) =>
            link.worktree === worktree &&
            link.note === name &&
            link.memberId === memberId;
          if (command === "team_note_link") {
            if (!mockNoteLinks.some(isLink)) {
              mockNoteLinks = [
                ...mockNoteLinks,
                { worktree, note: name, memberId },
              ];
            }
          } else {
            mockNoteLinks = mockNoteLinks.filter((link) => !isLink(link));
          }
          teamChanged();
          return null;
        }
        // Sample answers for channels, or workers started by a direct conversation in a test.
        case "team_worker_progress": {
          const [, bot, thread] = String(args.origin).split(":");
          return thread?.startsWith("ch-")
            ? structuredClone(DEMO_PROGRESS)
            : (mockBotWorkers.get(bot ?? "") ?? []).map(
                ({ memberId, role, running }) => ({
                  memberId,
                  role,
                  state: running ? "running" : "done",
                }),
              );
        }
        case "team_turn_changes":
          return String(args.messageId) === DEMO_REPORT_ID
            ? structuredClone(DEMO_CHANGES)
            : null;
        case "team_queries":
          return structuredClone(DEMO_QUERIES);
        case "team_set_linked": {
          const a = String(args.a);
          const b = String(args.b);
          if (args.linked) {
            checkLink(a, b);
            mockPairs = [...mockPairs, { from: a, to: b }];
          } else {
            mockPairs = mockPairs.filter(
              (pair) => pairKey(pair.from, pair.to) !== pairKey(a, b),
            );
          }
          return teamChanged();
        }
        case "bots_chatgpt_status":
          return structuredClone(chatGptStatus);
        case "bots_chatgpt_sign_in":
          chatGptStatus = { phase: "signingIn", email: null, detail: null };
          void finishMockSignIn();
          return structuredClone(chatGptStatus);
        case "bots_chatgpt_sign_out":
          chatGptStatus = { phase: "signedOut", email: null, detail: null };
          return structuredClone(chatGptStatus);
        case "bots_models": {
          const provider = String(args.provider);
          if (provider === "chatgpt") {
            if (!configSnapshot.config.bots.chatgpt.enabled)
              return { state: "disabled", models: [], detail: null };
            if (chatGptStatus.phase !== "signedIn")
              return { state: "signedOut", models: [], detail: null };
          }
          const alternate = botModelCatalogs.get(provider);
          if (alternate) {
            const result = structuredClone(alternate.catalog);
            await delay(alternate.delayMs);
            return result;
          }
          const models = sampleBotModels[provider];
          return models
            ? { state: "ready", models: structuredClone(models), detail: null }
            : { state: "unsupported", models: [], detail: null };
        }
        case "bots_list":
          return structuredClone(mockBots);
        case "bots_open_chat":
          return (
            mockChatQueue.get(
              `bot:${String(args.id)}:${String(args.thread)}`,
            ) ?? []
          );
        case "bots_message_previews":
          return mockBots.flatMap(({ id: bot }) => {
            const previews = (mockThreads.get(bot) ?? []).flatMap(
              ({ id: thread }) => {
                const message = lastPreviewMessage(
                  mockConversations.get(thread) ?? [],
                );
                return message
                  ? [
                      {
                        bot,
                        thread,
                        author: message.author,
                        at: message.at,
                        text: previewText(message).slice(0, 160),
                        pending: (mockThreads.get(bot) ?? [])
                          .filter(({ id }) =>
                            (mockConversations.get(id) ?? []).some(
                              (one) => one.request?.state === "pending",
                            ),
                          )
                          .map(({ id }) => `bot:${bot}:${id}`),
                      },
                    ]
                  : [];
              },
            );
            return previews.sort((a, b) => b.at - a.at).slice(0, 1);
          });
        case "bots_sync_hosts":
        case "bots_host_asks":
          return [];
        case "bots_move_state":
          return false;
        case "bots_move": {
          const [name] = String(args.id).split("@");
          const moved = args.host ? `${name}@${String(args.host)}` : name;
          mockBots = mockBots.map((bot) =>
            bot.id === args.id ? { ...bot, id: moved! } : bot,
          );
          mockInstructions.set(
            moved!,
            mockInstructions.get(String(args.id)) ?? "",
          );
          return moved;
        }
        case "avatar_list":
          return [...mockLooks[args.kind as AvatarKind]].map(
            ([id, definition]) => ({ id, definition }),
          );
        case "avatar_save": {
          const entries = mockLooks[args.kind as AvatarKind];
          const definition = JSON.parse(String(args.definition)) as {
            id: string;
          };
          let id = definition.id;
          if (!args.replace)
            for (let n = 2; entries.has(id); n += 1)
              id = `${definition.id}-${n}`;
          const saved = JSON.stringify({ ...definition, id });
          entries.set(id, saved);
          return { id, definition: saved };
        }
        case "avatar_delete":
          mockLooks[args.kind as AvatarKind].delete(String(args.id));
          return null;
        case "avatar_draft": {
          await new Promise((resolve) => setTimeout(resolve, 400));
          const drawn = args.kind === "mood" ? MOCK_MOOD : MOCK_ROCKET;
          // A description with "fail" answers with something that is not a definition.
          return String(args.description).includes("fail")
            ? "I cannot draw that."
            : `\`\`\`json\n${drawn}\n\`\`\``;
        }
        case "bots_create_on_host":
        case "bots_create": {
          const bot = args.bot as NewBot;
          const name = bot.name.trim();
          const created: BotSummary = {
            id: name
              .toLowerCase()
              .replace(/[^a-z0-9]+/g, "-")
              .replace(/^-|-$/g, ""),
            name,
            color: bot.color,
            face: bot.face,
            provider: bot.provider,
            model: bot.model,
            team: bot.team,
          };
          if (command === "bots_create_on_host") {
            created.id = `${created.id}@${String(args.host)}`;
          }
          mockBots = [...mockBots, created].sort((a, b) =>
            a.name.localeCompare(b.name),
          );
          mockInstructions.set(created.id, bot.instructions);
          mockTitles.set(created.id, null);
          return structuredClone(created);
        }
        case "bots_memory":
        case "bots_memory_save": {
          const id = String(args.id);
          if (command === "bots_memory_save") {
            mockMemories.set(id, String(args.text));
          }
          const text = mockMemories.get(id) ?? "";
          return {
            text,
            lines: text ? text.split("\n").length : 0,
            bytes: new TextEncoder().encode(text).length,
            loadedLines: text ? text.split("\n").length : 0,
            maxLines: 200,
            maxBytes: 24 * 1024,
          };
        }
        case "bots_get": {
          const id = String(args.id);
          const bot = mockBots.find((candidate) => candidate.id === id);
          if (!bot) {
            throw {
              kind: "invalidBot",
              message: "there is no bot with that id",
            };
          }
          const detail: BotDetail = {
            ...structuredClone(bot),
            title: mockTitles.get(id) ?? null,
            instructions: mockInstructions.get(id) ?? "",
            folder: `/home/mock/.lynx/bots/${id}`,
          };
          return detail;
        }
        case "bots_update_instructions": {
          const id = String(args.id);
          const bot = mockBots.find((candidate) => candidate.id === id);
          if (!bot) {
            throw {
              kind: "invalidBot",
              message: "there is no bot with that id",
            };
          }
          mockInstructions.set(id, String(args.instructions).trim());
          const detail: BotDetail = {
            ...structuredClone(bot),
            title: mockTitles.get(id) ?? null,
            instructions: mockInstructions.get(id) ?? "",
            folder: `/home/mock/.lynx/bots/${id}`,
          };
          return detail;
        }
        case "bots_update_profile": {
          const id = String(args.id);
          const profile = args.profile as BotProfile;
          const bot = mockBots.find((candidate) => candidate.id === id);
          if (!bot) {
            throw {
              kind: "invalidBot",
              message: "there is no bot with that id",
            };
          }
          bot.name = profile.name.trim();
          if (profile.face)
            bot.face = Object.values(profile.face).some(Boolean)
              ? profile.face
              : null;
          mockTitles.set(id, profile.title?.trim() || null);
          const detail: BotDetail = {
            ...structuredClone(bot),
            title: mockTitles.get(id) ?? null,
            instructions: mockInstructions.get(id) ?? "",
            folder: `/home/mock/.lynx/bots/${id}`,
          };
          return detail;
        }
        case "bots_home_list":
          return { topics: [], reports: [] };
        case "bots_home_read":
          return {
            text: mockInstructions.get(String(args.id)) ?? "",
            revision: "fixture-revision",
          };
        case "bots_catalog": {
          const bot = args.botId == null ? "" : String(args.botId);
          let remoteRevoked = false;
          const action = args.request as {
            action: string;
            provider?: DemoApp;
            flowId?: string;
            code?: string;
            accountId?: string;
            repositoryId?: string | null;
            canComment?: boolean;
          };
          if (action.action === "start" && action.provider) {
            const provider = action.provider;
            if (provider === "github" && githubUnavailable)
              throw {
                kind: "invalidBot",
                message: "GitHub sign-in unavailable.",
              };
            const id = `fixture-flow-${provider}`;
            const urls = {
              github: "https://github.com/login/oauth/authorize",
              linear: "https://mcp.linear.app/authorize",
              sentry: "https://mcp.sentry.dev/oauth/authorize",
            };
            demoFlows.set(id, {
              bot,
              provider,
              id,
              url: urls[provider],
              needsConnectionCode: provider === "github",
              retryAfterSecs: 2,
            });
          }
          if (action.flowId) {
            const flow = demoFlows.get(action.flowId);
            if (flow?.bot === bot) {
              const finish =
                (action.action === "poll" && !flow.needsConnectionCode) ||
                (action.action === "finishGitHub" && flow.needsConnectionCode);
              if (
                action.action === "finishGitHub" &&
                action.code !== demoGitHubCode
              )
                throw {
                  kind: "invalidBot",
                  message:
                    "The connection code was not accepted. Check it and try again.",
                };
              if (finish || action.action === "cancel")
                demoFlows.delete(flow.id);
              if (finish)
                demoAccounts.set(`fixture-account-${flow.provider}`, {
                  provider: flow.provider,
                  label:
                    flow.provider === "github"
                      ? "demo-owner"
                      : `Demo ${flow.provider}`,
                });
            }
          }
          if (action.accountId && demoAccounts.has(action.accountId)) {
            const assignments =
              demoAssignments.get(bot) ?? new Map<string, DemoGrant[]>();
            if (action.action === "assign") {
              const chosen = demoRepositories.find(
                (row) => row.id === action.repositoryId,
              );
              const existing = assignments.get(action.accountId) ?? [];
              assignments.set(
                action.accountId,
                chosen
                  ? [
                      ...existing.filter((grant) => grant.id !== chosen.id),
                      { ...chosen, canComment: !!action.canComment },
                    ]
                  : [],
              );
              demoAssignments.set(bot, assignments);
            } else if (action.action === "revokeRepository") {
              const left = (assignments.get(action.accountId) ?? []).filter(
                (grant) => grant.id !== action.repositoryId,
              );
              if (left.length) assignments.set(action.accountId, left);
              else assignments.delete(action.accountId);
            } else if (action.action === "revoke")
              assignments.delete(action.accountId);
            else if (action.action === "disconnect") {
              // Exercise both a confirmed provider revocation and a local-only removal.
              remoteRevoked =
                demoAccounts.get(action.accountId)?.provider !== "sentry";
              demoAccounts.delete(action.accountId);
              for (const rows of demoAssignments.values())
                rows.delete(action.accountId);
            }
          }
          const result = demoCatalog(bot);
          result.remoteRevoked = remoteRevoked;
          if (action.action === "repositories")
            result.repositories = demoRepositories;
          return result;
        }
        case "bots_held_triggers":
          return structuredClone(mockHeldTriggers);
        case "bots_triggers": {
          const bot = String(args.botId);
          const request = args.request as TriggerRequest;
          if (request.action === "run" || request.action === "dismiss") {
            const index = mockHeldTriggers.findIndex(
              (row) => row.id === request.id,
            );
            if (index >= 0) mockHeldTriggers.splice(index, 1);
          }
          const sources = demoSources(bot);
          const triggers = demoTriggerRows.get(bot) ?? [];
          if (request.action === "save") {
            const source = sources.find(
              (row) => row.id === request.config.sourceId,
            );
            if (
              !source ||
              !request.config.events.length ||
              request.config.events.some(
                (event) => !eventOptions(source).includes(event),
              ) ||
              ((request.config.label ||
                request.config.ignoreDrafts ||
                request.config.allowPublish ||
                request.config.checkProfile) &&
                !allowsPrFilters(request.config.events))
            ) {
              throw {
                kind: "invalidBot",
                message: "Choose matching events from a source.",
              };
            }
            if (request.id) {
              const saved = triggers.find((row) => row.id === request.id);
              if (saved) {
                saved.config = request.config;
                saved.enabled = false;
              }
            } else {
              triggers.push({
                id: crypto.randomUUID(),
                enabled: false,
                config: request.config as TriggerView_Serialize["config"],
                lastError: null,
              });
            }
          } else if (request.action === "enable") {
            const saved = triggers.find((row) => row.id === request.id);
            if (
              saved &&
              request.enabled &&
              !sources.some(
                (source) =>
                  source.id === saved.config.sourceId && source.active,
              )
            )
              throw {
                kind: "invalidBot",
                message: "The event source is paused.",
              };
            if (saved) saved.enabled = request.enabled;
          } else if (request.action === "remove") {
            const index = triggers.findIndex((row) => row.id === request.id);
            if (index >= 0) triggers.splice(index, 1);
          }
          demoTriggerRows.set(bot, triggers);
          return structuredClone({
            triggers,
            sources,
            runs: demoTriggerRuns.get(bot) ?? [],
          });
        }
        case "bots_connections": {
          const bot = String(args.botId);
          const request = args.request as ConnectionAction;
          const connections = demoConnectionRows.get(bot) ?? [];
          let signingSecret: string | null = null;
          const publicUrl = (row: ConnectionView, publicOrigin: string) =>
            publicOrigin
              ? {
                  ...row,
                  url: `${new URL(publicOrigin).origin}/hooks/${row.id}`,
                }
              : row;
          if (
            request.action === "reusableGitHubEvents" ||
            (request.action === "create" && request.kind === "githubEvents") ||
            request.action === "attachGitHubEvents"
          ) {
            const key = "fixture-account-github";
            const repositoryId = request.repositoryId;
            const grant = demoAssignments
              .get(bot)
              ?.get(key)
              ?.find((row) => row.id === repositoryId);
            if (!grant)
              throw {
                kind: "changeRefused",
                message: "Grant this bot access to that repository first.",
              };
            const choices = [...demoConnectionRows.values()]
              .flat()
              .filter(
                (row) =>
                  row.kind === "githubEvents" &&
                  !row.shared &&
                  row.repo === grant.label &&
                  !connections.some((link) => link.url === row.url),
              );
            if (request.action === "reusableGitHubEvents")
              return { connections: choices, signingSecret: null };
            if (request.action === "create") {
              const row = publicUrl(
                demoLocalConnection(
                  crypto.randomUUID().replaceAll("-", ""),
                  "githubEvents",
                  grant.label,
                  false,
                ),
                request.publicOrigin,
              );
              connections.push(row);
              demoWebhookGrants.set(row.id, grant.id);
              signingSecret = "fixture-github-signing-secret";
            } else {
              const existing = choices.find(
                (row) => row.id === request.sourceId,
              );
              if (!existing)
                throw {
                  kind: "changeRefused",
                  message: "Connection not found.",
                };
              const id = crypto.randomUUID();
              connections.push({ ...existing, id, shared: true });
              demoWebhookGrants.set(id, grant.id);
            }
          } else if (request.action === "create") {
            const row = publicUrl(
              demoLocalConnection(
                crypto.randomUUID().replaceAll("-", ""),
                request.kind,
                request.kind === "github" ? request.repo : "",
                false,
              ),
              request.publicOrigin,
            );
            connections.push({
              ...row,
              ...(request.kind === "generic" ? { signingVersion: 2 } : {}),
            });
            signingSecret = "fixture-signing-secret";
          } else if (request.action !== "list") {
            const index = connections.findIndex((row) => row.id === request.id);
            const row = connections[index];
            if (row && request.action === "test") row.tested = true;
            if (row?.tested && request.action === "setEnabled")
              row.enabled = request.enabled;
            if (row && request.action === "rotate") {
              row.enabled = false;
              row.tested = false;
              if (row.kind === "generic") row.signingVersion = 2;
              signingSecret = "fixture-rotated-signing-secret";
            }
            if (row && request.action === "remove")
              connections.splice(index, 1);
          }
          demoConnectionRows.set(bot, connections);
          if (request.action !== "list")
            void emit("bot-connections-changed", { bot });
          return structuredClone({
            connections: demoConnectionViews(bot),
            signingSecret,
          });
        }
        case "bots_execution_settings":
          return {
            mode: "worktree",
            isolationError: "Isolation is unavailable in the browser fixture.",
            alwaysHosts: [],
            tasks: [],
          };
        case "bots_default_project":
          return mockDefaultProjects.get(String(args.id)) ?? null;
        case "bots_set_default_project": {
          const id = String(args.id);
          const project =
            typeof args.projectId === "string" ? args.projectId : null;
          if (project && !repos.some((repo) => repo.id === project)) {
            throw {
              kind: "unknownRepo",
              message: "The project is not registered.",
            };
          }
          if (project) mockDefaultProjects.set(id, project);
          else mockDefaultProjects.delete(id);
          return null;
        }
        case "bots_update_setup": {
          const id = String(args.id);
          const setup = args.setup as BotSetup;
          const bot = mockBots.find((candidate) => candidate.id === id);
          if (!bot) {
            throw {
              kind: "invalidBot",
              message: "there is no bot with that id",
            };
          }
          bot.provider = setup.provider;
          bot.model = setup.model;
          bot.team = setup.team;
          const detail: BotDetail = {
            ...structuredClone(bot),
            title: mockTitles.get(id) ?? null,
            instructions: mockInstructions.get(id) ?? "",
            folder: `/home/mock/.lynx/bots/${id}`,
          };
          return detail;
        }
        case "bots_delete": {
          const id = String(args.id);
          mockBots = mockBots.filter((candidate) => candidate.id !== id);
          mockInstructions.delete(id);
          for (const thread of mockThreads.get(id) ?? [])
            mockConversations.delete(thread.id);
          mockThreads.delete(id);
          return null;
        }
        // The mock keeps no team or runs under a bot, so deleting one takes nothing else with it.
        case "bots_delete_impact":
          return { members: [], runningWorkers: 0, runs: 0 };
        case "bots_workers":
          return structuredClone(mockBotWorkers.get(String(args.id)) ?? []);
        case "bots_grants":
          return structuredClone(mockGrants.get(String(args.id)) ?? []);
        case "bots_approve_access": {
          const id = String(args.id);
          const turn = (mockConversations.get(String(args.thread)) ?? []).find(
            (message) => message.id === String(args.messageId),
          );
          if (!turn?.request || turn.request.state !== "pending") {
            throw {
              kind: "invalidBot",
              message:
                "there is no access request waiting for an answer with that id",
            };
          }
          const { kind, repoId, items = [] } = turn.request;
          const previous = mockGrants.get(id) ?? [];
          if (
            kind === "workers" &&
            !previous.some((grant) => grant.id === repoId)
          ) {
            throw {
              kind: "invalidBot",
              message:
                "this old request cannot restore project access; ask for project access again",
            };
          }
          turn.request = { ...turn.request, state: "approved" };
          if (kind === "commands") {
            mockCommands.set(id, [
              ...new Set([...(mockCommands.get(id) ?? []), ...items]),
            ]);
          } else if (
            kind === "project" &&
            repoId &&
            !previous.some((grant) => grant.id === repoId)
          ) {
            mockGrants.set(id, [
              ...previous,
              { id: repoId, name: items[0] ?? "" },
            ]);
          }
          // The bot goes on once it is approved, and its answer is kept in the conversation.
          const answer = `Obrigado! Vou usar ${items.join(", ")}.`;
          (mockConversations.get(String(args.thread)) ?? []).push({
            id: crypto.randomUUID(),
            author: "bot",
            text: answer,
            at: Math.floor(Date.now() / 1000),
            speaker: id,
          });
          return { ok: true, text: answer };
        }
        case "bots_deny_access": {
          const turn = (mockConversations.get(String(args.thread)) ?? []).find(
            (message) => message.id === String(args.messageId),
          );
          if (!turn?.request || turn.request.state !== "pending") {
            throw {
              kind: "invalidBot",
              message:
                "there is no access request waiting for an answer with that id",
            };
          }
          turn.request = { ...turn.request, state: "denied" };
          return null;
        }
        case "bots_revoke_access": {
          const id = String(args.id);
          const kept = (mockGrants.get(id) ?? []).filter(
            (grant) => grant.id !== String(args.repoId),
          );
          mockGrants.set(id, kept);
          return structuredClone(kept);
        }
        case "bots_jev_status":
          return { configured: mockJevKey };
        case "bots_jev_save_key":
          mockJevKey = true;
          return { configured: true };
        case "bots_jev_clear_key":
          mockJevKey = false;
          return { configured: false };
        case "bots_jev_test":
          return mockJevKey
            ? { ok: true, latencyMs: 340, reason: null }
            : { ok: false, latencyMs: 0, reason: "no key saved" };
        case "bots_running_commands":
          return structuredClone(mockRunning.get(String(args.id)) ?? []);
        case "bots_stop_command": {
          const id = String(args.id);
          mockRunning.set(
            id,
            (mockRunning.get(id) ?? []).map((one) =>
              one.session === String(args.session)
                ? { ...one, running: false }
                : one,
            ),
          );
          void emit("bot-commands-changed", { bot: id });
          return null;
        }
        case "bots_allowed_commands":
          return structuredClone(mockCommands.get(String(args.id)) ?? []);
        case "bots_allow_commands": {
          const id = String(args.id);
          const patterns = (args.patterns as string[]).map((p) => p.trim());
          const refused = patterns.find(
            (p) => !p || /^(\*|(ba|z|fi)?sh|sudo|env)(\s|$)/.test(p),
          );
          if (refused !== undefined || patterns.length === 0) {
            throw {
              kind: "invalidBot",
              message: `that command pattern is not allowed: "${refused ?? ""}" would allow everything`,
            };
          }
          const next = [
            ...new Set([...(mockCommands.get(id) ?? []), ...patterns]),
          ];
          mockCommands.set(id, next);
          return structuredClone(next);
        }
        case "bots_disallow_command": {
          const id = String(args.id);
          const kept = (mockCommands.get(id) ?? []).filter(
            (pattern) => pattern !== String(args.pattern),
          );
          mockCommands.set(id, kept);
          return structuredClone(kept);
        }
        case "bots_skills":
          return structuredClone(
            (mockSkills.get(String(args.id)) ?? []).filter(
              (skill) => skill.enabled,
            ),
          );
        case "bots_skills_inventory":
          return structuredClone(mockSkills.get(String(args.id)) ?? []);
        case "bots_skill_preview":
        case "bots_skill_inspect": {
          const name = String(
            args.name ?? String(args.path).split("/").pop() ?? "skill",
          );
          return {
            name,
            files: ["SKILL.md", "examples/review.md"],
            markdown: `---\nname: ${name}\ndescription: Skill ${name}\n---\nReview the change and summarize the checks.`,
            digest: `review:${name}`,
          };
        }
        case "bots_skill_add":
        case "bots_skill_install_reviewed": {
          const id = String(args.id);
          const name = String(
            args.name ?? String(args.path).split("/").pop() ?? "skill",
          );
          const skills = mockSkills.get(id) ?? [];
          if (skills.some((skill) => skill.name === name)) {
            throw {
              kind: "invalidBot",
              message: "the bot already has a skill with that name",
            };
          }
          if (
            command === "bots_skill_install_reviewed" &&
            args.digest !== `review:${name}`
          ) {
            throw {
              kind: "invalidBot",
              message: "the skill changed after review",
            };
          }
          const next = [
            ...skills,
            { name, description: `Skill ${name}`, enabled: true },
          ];
          mockSkills.set(id, next);
          return structuredClone(next);
        }
        case "bots_skill_set_enabled": {
          const id = String(args.id);
          const next = (mockSkills.get(id) ?? []).map((skill) =>
            skill.name === args.name
              ? { ...skill, enabled: Boolean(args.enabled) }
              : skill,
          );
          mockSkills.set(id, next);
          return structuredClone(next);
        }
        case "bots_skill_remove": {
          const id = String(args.id);
          const kept = (mockSkills.get(id) ?? []).filter(
            (skill) => skill.name !== String(args.name),
          );
          mockSkills.set(id, kept);
          return structuredClone(kept);
        }
        case "bots_mcp_rules":
          return structuredClone(mcpRulesOf(String(args.bot)));
        case "bots_mcp_set_rule": {
          const bot = String(args.bot);
          const server = String(args.server);
          if (
            !(mockMcp.get(bot) ?? []).some((known) => known.name === server)
          ) {
            throw {
              kind: "unknownMcp",
              message: "the bot has no MCP server with that name",
            };
          }
          const rules = mockMcpRules.get(bot) ?? new Map();
          rules.set(server, {
            mode: args.mode as "none" | "all" | "tools",
            tools: [...(args.tools as string[])],
          });
          mockMcpRules.set(bot, rules);
          return structuredClone(mcpRulesOf(bot));
        }
        // The dev mock holds no request for a bot to wait on, so none is listed and no answer is needed.
        case "bots_mcp_pending":
          return [];
        case "bots_mcp_answer":
          return null;
        case "bots_secrets":
          return [];
        case "bots_secret_set":
          return args.value === null ? [] : [args.name];
        case "bots_mcp_servers":
          return structuredClone(mockMcp.get(String(args.id)) ?? []);
        case "bots_mcp_probe": {
          const found = (mockMcp.get(String(args.id)) ?? []).find(
            (server) => server.name === args.name,
          );
          return found
            ? { status: "connected", tools: ["read_docs"] }
            : {
                status: "failed",
                message: "The MCP server is not configured.",
              };
        }
        case "bots_mcp_review":
        case "bots_mcp_add_reviewed": {
          const id = String(args.id);
          let parsed: {
            mcpServers?: Record<string, { command?: string; url?: string }>;
          };
          try {
            parsed = JSON.parse(String(args.config));
          } catch {
            throw {
              kind: "invalidBot",
              message: "the MCP servers are not valid: it is not valid JSON",
            };
          }
          const servers = new Map(
            (mockMcp.get(id) ?? []).map((server) => [server.name, server]),
          );
          const incoming = Object.entries(parsed.mcpServers ?? {}).map(
            ([name, entry]) => ({
              name,
              kind: entry.url ? ("url" as const) : ("command" as const),
              target: entry.url
                ? new URL(entry.url).origin
                : (entry.command ?? ""),
            }),
          );
          if (command === "bots_mcp_review") {
            return {
              servers: incoming,
              replacing: incoming
                .filter((server) => servers.has(server.name))
                .map((server) => server.name),
              digest: "mock-reviewed-mcp",
            };
          }
          if (
            command === "bots_mcp_add_reviewed" &&
            args.digest !== "mock-reviewed-mcp"
          ) {
            throw {
              kind: "invalidBot",
              message: "the config changed after review",
            };
          }
          for (const entry of incoming) servers.set(entry.name, entry);
          const next = [...servers.values()].sort((a, b) =>
            a.name.localeCompare(b.name),
          );
          mockMcp.set(id, next);
          return structuredClone(next);
        }
        case "bots_mcp_remove": {
          const id = String(args.id);
          const kept = (mockMcp.get(id) ?? []).filter(
            (server) => server.name !== String(args.name),
          );
          mockMcp.set(id, kept);
          return structuredClone(kept);
        }
        case "channels_update_members": {
          const id = String(args.id);
          const channel = mockChannels.find((candidate) => candidate.id === id);
          if (!channel) {
            throw {
              kind: "invalidBot",
              message: "there is no channel with that id",
            };
          }
          channel.members = [...new Set(args.members as string[])];
          return structuredClone(channel);
        }
        case "channels_delete": {
          const id = String(args.id);
          if (!mockChannels.some((candidate) => candidate.id === id)) {
            throw {
              kind: "invalidBot",
              message: "there is no channel with that id",
            };
          }
          mockChannels = mockChannels.filter(
            (candidate) => candidate.id !== id,
          );
          return null;
        }
        case "channels_list":
          return structuredClone(mockChannels);
        case "channels_create": {
          const channel = args.channel as NewChannel;
          const name = channel.name.trim();
          const created: ChannelSummary = {
            id: name
              .toLowerCase()
              .replace(/[^a-z0-9]+/g, "-")
              .replace(/^-|-$/g, ""),
            name,
            members: channel.members,
          };
          mockChannels = [...mockChannels, created].sort((a, b) =>
            a.name.localeCompare(b.name),
          );
          return structuredClone(created);
        }
        case "bots_private_stopped":
          return privateChat ? ["dm.lead.scout"] : [];
        case "channels_open_chat":
          return mockChatQueue.get(`channel:${String(args.id)}`) ?? [];
        case "bots_activity":
          return {
            revision: 0,
            removedReplies: [],
            runs: structuredClone(
              mockActivity.get(String(args.conversation)) ?? [],
            ),
          };
        case "bots_work": {
          const rows = (mockBotWorkers.get(String(args.bot)) ?? []).map(
            (row): BotWorkItem => ({
              id: `fixture:${row.memberId}`,
              memberId: row.memberId,
              role: row.role,
              task: row.task,
              acceptance: "Report the checked behavior with an isolated test.",
              teamWorktree: row.worktreePath,
              executionWorktree: row.worktreePath,
              sessionId: row.sessionId,
              origin: args.origin == null ? null : String(args.origin),
              status:
                row.taskState === "done"
                  ? "done"
                  : row.taskState === "failed"
                    ? "failed"
                    : row.agentStatus === "needsYou"
                      ? "needsYou"
                      : row.running
                        ? "working"
                        : "waiting",
              dependsOn: [],
              agent: "claude",
              model: "sonnet",
              reports:
                row.taskState === "done"
                  ? [
                      {
                        id: `report:${row.memberId}`,
                        kind: "done",
                        body: "Verified the behavior in the isolated worktree.",
                        createdAt: Math.floor(Date.now() / 1000),
                        hasChanges: false,
                      },
                    ]
                  : [],
            }),
          );
          return rows;
        }
        case "bots_conversation_page": {
          const key = String(args.conversation);
          const history = mockConversations.get(key.split(":")[2]) ?? [];
          const before =
            args.before == null
              ? -1
              : history.findIndex((m) => m.id === args.before);
          const around =
            args.around == null
              ? -1
              : history.findIndex((m) => m.id === args.around);
          const after =
            args.after == null
              ? -1
              : history.findIndex((m) => m.id === args.after);
          const limit = Number(args.limit);
          const end =
            after >= 0
              ? Math.min(history.length, after + limit + 1)
              : around >= 0
                ? Math.min(
                    history.length,
                    Math.max(0, around - Math.floor(limit / 2)) + limit,
                  )
                : before >= 0
                  ? before
                  : history.length;
          const start = after >= 0 ? after + 1 : Math.max(0, end - limit);
          const visible = history.slice(start, end);
          return structuredClone({
            messages: visible,
            olderCursor: start > 0 ? (visible[0]?.id ?? null) : null,
            newerCursor:
              end < history.length ? (visible.at(-1)?.id ?? null) : null,
            pendingRequests: history.filter(
              (m, index) =>
                (index < start || index >= end) &&
                m.request &&
                (m.request.state ?? "pending") === "pending",
            ),
          });
        }
        case "bots_conversation":
          return structuredClone(
            mockConversations.get(String(args.thread)) ?? [],
          );
        case "bots_threads":
          return structuredClone(
            [...threadsOfMockBot(String(args.id))].sort(
              (a, b) => b.updatedAt - a.updatedAt,
            ),
          );
        case "bots_thread_create": {
          const created = newMockThread();
          threadsOfMockBot(String(args.id)).unshift(created);
          return structuredClone(created);
        }
        case "bots_thread_rename": {
          const found = threadsOfMockBot(String(args.id)).find(
            (thread) => thread.id === String(args.thread),
          );
          if (!found) {
            throw {
              kind: "invalidBot",
              message: "there is no thread with that id",
            };
          }
          found.title = String(args.title).trim();
          return structuredClone(found);
        }
        case "bots_thread_delete": {
          const id = String(args.id);
          if (mockSlow.has(`${id}:${String(args.thread)}`)) {
            throw {
              kind: "invalidBot",
              message:
                "the bot is answering: change it once its reply is written",
            };
          }
          mockThreads.set(
            id,
            threadsOfMockBot(id).filter(
              (thread) => thread.id !== String(args.thread),
            ),
          );
          mockConversations.delete(String(args.thread));
          return null;
        }
        // Stopping a turn is stopping the bot's answer: the mock has one answer at a time.
        case "bots_stop_turn":
        case "bots_stop": {
          const slow = `${String(args.id)}:${String(args.thread)}`;
          if (!mockSlow.has(slow)) return false;
          mockStopRequested.add(slow);
          return true;
        }
        // A send while the bot answers waits in the thread's queue, as the backend keeps it; the queued turns answer
        // in order, each one as bots_chat answers.
        case "bots_turns":
          return structuredClone(mockTurns.get(threadKeyOf(args)) ?? []);
        case "bots_read_image":
        case "bots_save_image": {
          const card = (mockConversations.get(String(args.thread)) ?? []).find(
            (message) => message.image?.id === args.image,
          );
          const data = card?.image && mockImageBytes.get(card.image.id);
          if (!data) throw { kind: "unknown", message: "Image unavailable." };
          return command === "bots_save_image"
            ? true
            : { mime: "image/png", data };
        }
        case "bots_queue_send":
        case "bots_send_image":
        case "bots_stop_and_send": {
          const key = threadKeyOf(args);
          const turns = mockTurns.get(key) ?? [];
          const question: ChatMessage = {
            id: String(args.turn),
            author: "user",
            text: String(args.text).trim(),
            at: Math.floor(Date.now() / 1000),
          };
          if (command === "bots_send_image") {
            const upload = args.image as { name: string; data: string };
            const id = crypto.randomUUID();
            question.image = {
              id,
              name: upload.name,
              width: 64,
              height: 48,
              provider: "claude",
            };
            mockImageBytes.set(id, upload.data);
          }
          if (mockAnswering.has(key)) {
            turns.push({ question, state: "queued" });
            mockTurns.set(key, turns);
            announceTurns(args);
            return { status: "queued" };
          }
          turns.push({ question, state: "running" });
          mockTurns.set(key, turns);
          announceTurns(args);
          const reply = await answerQueue(args);
          return { status: "answered", reply };
        }
        case "bots_retry":
          return {
            status: "answered",
            reply: { ok: true, text: "Resposta de teste." },
          };
        case "bots_queue_cancel": {
          const key = threadKeyOf(args);
          const turns = mockTurns.get(key) ?? [];
          const at = turns.findIndex(
            (record) =>
              record.question.id === String(args.turn) &&
              record.state === "queued",
          );
          if (at < 0) {
            throw {
              kind: "turnNotQueued",
              message: "it already started, was answered, or was cancelled",
            };
          }
          turns.splice(at, 1);
          announceTurns(args);
          return null;
        }
        case "bots_queue_run":
          return null;
        case "bots_chat": {
          const id = String(args.id);
          const thread = String(args.thread);
          const bot = mockBots.find((candidate) => candidate.id === id);
          if (!bot) {
            throw {
              kind: "invalidBot",
              message: "there is no bot with that id",
            };
          }
          const text = String(args.text).trim();
          const log = mockConversations.get(thread) ?? [];
          const image = (mockTurns.get(threadKeyOf(args)) ?? []).find(
            (record) => record.question.id === args.turn,
          )?.question.image;
          // The first message titles the thread, as the backend does.
          const titled = threadsOfMockBot(id).find((one) => one.id === thread);
          if (titled && log.length === 0 && !titled.title)
            titled.title = text.slice(0, 40);
          // A queued send carries its turn, which is the message's id, as the backend keeps it.
          log.push({
            id: typeof args.turn === "string" ? args.turn : crypto.randomUUID(),
            author: "user",
            text,
            ...(image ? { image } : {}),
            at: Math.floor(Date.now() / 1000),
          });
          mockConversations.set(thread, log);
          if (image) {
            const attachment = {
              ...image,
              id: crypto.randomUUID(),
              name: "bot-preview.png",
              provider: null,
            };
            const data = mockImageBytes.get(image.id);
            if (data) mockImageBytes.set(attachment.id, data);
            const message: ChatMessage = {
              id: crypto.randomUUID(),
              author: "bot",
              text: "",
              at: Math.floor(Date.now() / 1000),
              image: attachment,
            };
            const answer = "Image received.";
            log.push(
              {
                ...message,
                id: crypto.randomUUID(),
                text: answer,
                image: undefined,
              },
              message,
            );
            void emit("chat-message-added", {
              thread: `bot:${id}:${thread}`,
              message,
            });
            return { ok: true, text: answer };
          }
          // Asking to read a registered repository leaves a request in the chat, as the backend does.
          if (text.includes("acesso ao lynx")) {
            // The backend retains the request while writing, then publishes the reply and
            // its card together. Only the prefix has streamed when the text is saved.
            const prefix = "Pedi à pessoa para ler o lynx.";
            const answer = `${prefix}\n\n${"Vou revisar apenas os arquivos pedidos e te contar o que encontrei. ".repeat(9)}\n\nAguardo sua decisão.`;
            const replyId = `${args.turn ?? crypto.randomUUID()}-reply`;
            await emit("bot-reply-delta", {
              thread: `bot:${id}:${thread}`,
              author: id,
              text: prefix,
            });
            await new Promise((resolve) => setTimeout(resolve, 500));
            log.push({
              id: replyId,
              author: "bot",
              text: answer,
              at: Math.floor(Date.now() / 1000),
            });
            const request: ChatMessage = {
              id: crypto.randomUUID(),
              author: "bot",
              text: "Preciso ler o código do lynx para responder.",
              at: Math.floor(Date.now() / 1000),
              speaker: id,
              request: {
                kind: "project",
                items: ["lynx"],
                repoId: "lynx",
                state: "pending",
                afterReply: replyId,
              },
            };
            log.push(request);
            return { ok: true, text: answer };
          }
          // A slow reply the person can stop: what was written stays, marked as stopped.
          if (text.includes("demora")) {
            void emit("bot-reply-delta", {
              thread: `bot:${id}:${thread}`,
              author: id,
              text: "Começando a escrever",
            });
            const slow = `${id}:${thread}`;
            mockSlow.add(slow);
            const started = Date.now();
            while (
              !mockStopRequested.has(slow) &&
              Date.now() - started < 8000
            ) {
              await new Promise((resolve) => setTimeout(resolve, 50));
            }
            mockSlow.delete(slow);
            mockStopRequested.delete(slow);
            log.push({
              id: crypto.randomUUID(),
              author: "bot",
              text: "Começando a escrever",
              at: Math.floor(Date.now() / 1000),
              stopped: true,
            });
            return { ok: true, text: "Começando a escrever" };
          }
          // A reply with a block of code, to copy from.
          if (text.includes("mostra um comando")) {
            const answer =
              "Rode isto:\n\n```bash\nminha-cli serve --port 8080\n```\n\nDepois abra o navegador.";
            log.push({
              id: crypto.randomUUID(),
              author: "bot",
              text: answer,
              at: Math.floor(Date.now() / 1000),
            });
            return { ok: true, text: answer };
          }
          // A command the bot leaves running shows in its Agents tab.
          if (text.includes("deixa rodando")) {
            mockRunning.set(id, [
              {
                session: "t1",
                command: "minha-cli serve",
                running: true,
                startedAt: Math.floor(Date.now() / 1000),
                output: "listening on 8080",
              },
            ]);
            void emit("bot-commands-changed", { bot: id });
            const answer = "Iniciei minha-cli serve.";
            log.push({
              id: crypto.randomUUID(),
              author: "bot",
              text: answer,
              at: Math.floor(Date.now() / 1000),
            });
            return { ok: true, text: answer };
          }
          // A granted project lets the bot read and coordinate workers without asking again.
          if (text.includes("lançar um agente")) {
            const granted = (mockGrants.get(id) ?? []).some(
              (grant) => grant.id === "lynx",
            );
            const answer = granted
              ? "Certo! Vou lançar agentes em lynx."
              : "Pedi acesso ao projeto lynx para lançar agentes.";
            const replyId = crypto.randomUUID();
            log.push({
              id: replyId,
              author: "bot",
              text: answer,
              at: Math.floor(Date.now() / 1000),
            });
            if (!granted) {
              log.push({
                id: crypto.randomUUID(),
                author: "bot",
                text: "Vou pedir a um agente para revisar o PR.",
                at: Math.floor(Date.now() / 1000),
                speaker: id,
                request: {
                  kind: "project",
                  items: ["lynx"],
                  repoId: "lynx",
                  state: "pending",
                  afterReply: replyId,
                },
              });
            }
            return { ok: true, text: answer };
          }
          // Asking to run commands leaves the same kind of card, listing the patterns.
          if (text.includes("rodar a cli")) {
            const answer = "Pedi à pessoa: rodar minha-cli *, git status";
            log.push({
              id: crypto.randomUUID(),
              author: "bot",
              text: answer,
              at: Math.floor(Date.now() / 1000),
            });
            const request: ChatMessage = {
              id: crypto.randomUUID(),
              author: "bot",
              text: "Preciso rodar a CLI para fazer a tarefa.",
              at: Math.floor(Date.now() / 1000),
              speaker: id,
              request: {
                kind: "commands",
                items: ["minha-cli *", "git status"],
                repoId: null,
                state: "pending",
              },
            };
            log.push(request);
            void emit("chat-message-added", {
              thread: `bot:${id}:${thread}`,
              message: request,
            });
            return { ok: true, text: answer };
          }
          // A reply that does not come is kept as an error line, as the backend keeps it.
          if (text.includes("falhar")) {
            const failure = "Claude did not answer.";
            log.push({
              id: crypto.randomUUID(),
              author: "error",
              text: failure,
              at: Math.floor(Date.now() / 1000),
            });
            return { ok: false, text: failure };
          }
          // The engine writes its reply in pieces, and so does the mock, with Markdown in it.
          const reply = `Oi! Sou ${bot.name}. Você disse: "${text}".\n\n**Hoje:**\n- Reunião às 10h\n- Revisar o PR\n\nVeja [a agenda](https://example.com/agenda).`;
          // The engine takes a moment before its first piece, so the reply row says it is working for that long.
          for (const [index, piece] of reply.split(/(?<=\s)/).entries()) {
            await delay(index === 0 ? 800 : 60);
            void emit("bot-reply-delta", {
              thread: `bot:${id}:${thread}`,
              author: id,
              text: piece,
            });
          }
          log.push({
            id: crypto.randomUUID(),
            author: "bot",
            text: reply,
            at: Math.floor(Date.now() / 1000),
          });
          return { ok: true, text: reply };
        }
        case "update_config": {
          const next = args.config as AppConfig;
          if (configSnapshot.fileBroken) {
            throw {
              kind: "brokenConfigFile",
              message: "the config file is not valid JSON",
            };
          }
          const issue = configIssue(next);
          if (issue) throw { kind: "invalidConfig", message: issue };
          configSnapshot = {
            ...configSnapshot,
            config: structuredClone(next),
            fileExists: true,
          };
          stopPerformanceIfDisabled();
          return structuredClone(configSnapshot);
        }
        case "open_config_file":
          probe.configFileOpened = true;
          return null;
        case "list_folders":
          return structuredClone(folders);
        case "create_folder": {
          const name = String(args.name ?? "").trim();
          if (!name)
            throw {
              kind: "invalidName",
              message: "invalid name: the folder name is empty",
            };
          const parentId = (args.parentId as string | null) ?? null;
          validateGroupParent(parentId);
          const folder: Folder = {
            id: `f${++nextFolderId}`,
            name,
            parentId,
            collapsed: false,
            sourcePath: null,
            linkedRootId: null,
            missing: false,
          };
          folders.push(folder);
          const sourcePath = (args.sourcePath as string | null) ?? null;
          if (sourcePath) linkMockFolder(folder, sourcePath);
          return structuredClone(folder);
        }
        case "preview_linked_folder": {
          const path = String(args.path);
          if (path.endsWith("/repo-itself"))
            throw {
              kind: "linkedFolder",
              message: `${path} is a git repository; add it as a project instead`,
            };
          return { folders: 1, projects: 2, truncated: false };
        }
        case "rescan_linked_folder": {
          const roots = folders.filter(
            (f) =>
              f.linkedRootId === f.id &&
              (args.folderId == null || f.id === args.folderId),
          );
          if (args.folderId != null && roots.length === 0)
            findFolder(args.folderId);
          let changed = linkedChanged;
          linkedChanged = false;
          for (const name of clonedIntoLinked.splice(0)) {
            const root = roots[0];
            if (!root?.sourcePath) continue;
            const repo = addMockRepo(`${root.sourcePath}/${name}`);
            repo.folderId = root.id;
            repo.linkedRootId = root.id;
            changed = true;
          }
          return changed;
        }
        case "unlink_folder": {
          const root = findFolder(args.folderId);
          if (root.linkedRootId !== root.id)
            throw {
              kind: "linkedFolder",
              message: "this folder is not linked to a folder on disk",
            };
          for (const f of folders)
            if (f.linkedRootId === root.id) {
              f.linkedRootId = null;
              f.sourcePath = null;
              f.missing = false;
            }
          for (const r of repos)
            if (r.linkedRootId === root.id) {
              r.linkedRootId = null;
              r.missing = false;
            }
          return null;
        }
        case "rename_folder": {
          const folder = findFolder(args.folderId);
          folder.name = String(args.name ?? "").trim() || folder.name;
          return structuredClone(folder);
        }
        case "move_folder": {
          const folder = findFolder(args.folderId);
          const parentId = (args.parentId as string | null) ?? null;
          if (parentId) findFolder(parentId);
          if (parentId && descendantsOf(folder.id).has(parentId)) {
            throw {
              kind: "folderCycle",
              message:
                "a folder cannot be moved into itself or into one of its own folders",
            };
          }
          validateGroupParent(parentId);
          if (parentId && !folder.parentId) throw invalidDepth;
          folder.parentId = parentId;
          return null;
        }
        case "delete_folder": {
          const folder = findFolder(args.folderId);
          if (folder.linkedRootId && folder.linkedRootId !== folder.id)
            throw {
              kind: "linkedFolder",
              message:
                "this folder mirrors a folder on disk; unlink the folder it belongs to first",
            };
          if (folder.linkedRootId === folder.id) {
            for (const f of folders)
              if (f.linkedRootId === folder.id) {
                f.linkedRootId = null;
                f.sourcePath = null;
                f.missing = false;
              }
            for (const r of repos)
              if (r.linkedRootId === folder.id) {
                r.linkedRootId = null;
                r.missing = false;
              }
          }
          for (const child of folders)
            if (child.parentId === folder.id) child.parentId = folder.parentId;
          for (const repo of repos)
            if (repo.folderId === folder.id) repo.folderId = folder.parentId;
          folders.splice(folders.indexOf(folder), 1);
          return null;
        }
        case "set_folder_collapsed":
          findFolder(args.folderId).collapsed = Boolean(args.collapsed);
          return null;
        case "move_repo": {
          const repo = repos.find((r) => r.id === args.repoId);
          if (!repo)
            throw {
              kind: "repoNotFound",
              message: `repository not found: ${String(args.repoId)}`,
            };
          const folderId = (args.folderId as string | null) ?? null;
          validateProjectDestination(folderId);
          repo.folderId = folderId;
          repo.linkedRootId = null;
          return null;
        }
        case "sidebar_icons_get":
          return Object.fromEntries(
            (args.ids as string[]).flatMap((id) => {
              const icon = sidebarIcons.get(`${args.kind}:${id}`);
              return icon ? [[id, icon]] : [];
            }),
          );
        case "sidebar_icon_save": {
          const key = `${args.kind}:${args.id}`;
          const data = args.data as string | null;
          if (data === null) sidebarIcons.delete(key);
          else sidebarIcons.set(key, data);
          return data;
        }
        case "remote_hosts":
          return structuredClone(mockRemoteHosts);
        case "remote_ssh_hosts":
          return ["build-pc", "gaming-pc"];
        case "remote_ssh_alias_draft":
        case "remote_ssh_alias_add": {
          const [user, address] = String(args.target).split("@");
          return command === "remote_ssh_alias_add"
            ? address
            : {
                alias: address,
                block: `Host ${address}\n  HostName ${address}\n  User ${user}\n`,
              };
        }
        case "remote_machine_check":
          return {
            ssh: "ready",
            detail: null,
            fingerprint: null,
            tools: {
              git: "ready",
              gh: "ready",
              packageManager: "apt",
              privilege: "sudoPrompt",
              result: "checked",
            },
            agents: [
              { agent: "claude", installed: true, signedIn: true },
              { agent: "codex", installed: true, signedIn: false },
              { agent: "opencode", installed: false, signedIn: false },
            ],
            ghSignedIn: true,
            health: {
              diskFreeMib: 82000,
              diskMib: 196000,
              memoryFreeMib: 9100,
              memoryMib: 16000,
              serverOutdated: false,
            },
          };
        case "remote_accounts_local":
          return ["claude", "codex", "github"];
        case "remote_accounts_copy":
          return [];
        case "remote_host_sessions":
          return args.id === MOCK_HOST_ID
            ? [
                {
                  id: "host-shell",
                  cwd: "/home/dev/web-app",
                  pid: 4242,
                  memoryMib: 186,
                  cpuPercent: 3,
                },
              ]
            : [];
        case "remote_host_session_stop":
        case "remote_host_server_update":
        case "remote_host_probe":
          if (mockRemoteHosts[0]?.status !== "connected")
            throw new Error("Could not reach the host.");
          return null;
        case "remote_host_folders": {
          const path = String(args.path) || "/home/dev";
          return {
            path,
            git: path.endsWith("web-app"),
            folders: [
              { name: "web-app", git: true },
              { name: "notes", git: false },
            ],
          };
        }
        case "remote_repo_origin":
          return "git@github.com:dev/web-app.git";
        case "remote_checkouts":
          return structuredClone(mockRemoteCheckouts);
        case "remote_previews":
          return structuredClone([...mockRemotePreviews.values()]);
        case "remote_preview_start":
          return structuredClone(
            mockStartPreview(String(args.hostId), Number(args.remotePort)),
          );
        case "remote_preview_stop":
          mockRemotePreviews.delete(String(args.id));
          return null;
        case "remote_worktree_agents":
          return String(args.worktreePath).startsWith("lynx-ssh:")
            ? ["codex", "opencode"]
            : [];
        case "remote_worktree_ports":
          return String(args.worktreePath).startsWith("lynx-ssh:")
            ? [5173]
            : [];
        case "remote_worktree_preview_open": {
          return mockBrowser.createBackgroundPage(
            {
              kind: "workspace",
              worktreePath: String(args.worktreePath),
            },
            `http://localhost:${args.port}/`,
            `localhost:${args.port}`,
          );
        }
        case "remote_host_preview_open": {
          const preview = mockRemotePreviews.get(String(args.id));
          if (!preview) {
            throw { kind: "internal", message: "preview not found" };
          }
          return mockBrowser.createBackgroundPage(
            {
              kind: "workspace",
              worktreePath: `lynx-remote-host:${args.hostId}`,
            },
            preview.url,
            `localhost:${preview.remotePort}`,
          );
        }
        case "remote_host_preview_open_external":
          return null;
        case "prepare_agent_prompt":
          lastAgentPrompt = String(args.prompt);
          return "/tmp/lynx-prompts/prompt-mock.md";
        case "list_repos":
          // Copies, like real IPC: the app must never share memory with the backend.
          return structuredClone(repos);
        case "list_worktrees":
          return structuredClone(worktrees[String(args.repoId)] ?? []);
        case "repo_refs":
          return {
            defaultBase: "origin/main",
            refs: [
              "main",
              "origin/main",
              "feat/auth",
              "fix/pty",
              "origin/release",
            ],
          };
        case "plugin:dialog|open":
          return "/home/dev/web-app";
        case "add_repo": {
          const folderId = (args.folderId as string | null) ?? null;
          validateProjectDestination(folderId);
          return structuredClone(addMockRepo(String(args.path), folderId));
        }
        case "create_project": {
          const name = String(args.name).trim();
          if (!name || /[/\\:*?"<>|]/.test(name))
            throw {
              kind: "invalidName",
              message: `invalid name: ${name || "the project name is empty"}`,
            };
          const folderId = (args.folderId as string | null) ?? null;
          validateProjectDestination(folderId);
          return structuredClone(
            addMockRepo(`${String(args.parentPath)}/${name}`, folderId),
          );
        }
        case "remove_repo":
          repos.splice(
            repos.findIndex((r) => r.id === args.repoId),
            1,
          );
          return null;
        case "create_worktree": {
          await delay(1200);
          const name = String(args.name).trim();
          if (/\s/.test(name)) {
            throw {
              kind: "invalidName",
              message: `invalid name: ${name} is not a valid branch name`,
            };
          }
          const repo = repos.find((r) => r.id === args.repoId);
          const created = worktree(
            repo?.path ?? "/home/dev/repo",
            name.replaceAll("/", "-"),
            name,
            String(args.baseRef ?? "origin/main"),
          );
          worktrees[String(args.repoId)] = [
            ...(worktrees[String(args.repoId)] ?? []),
            created,
          ];
          return created;
        }
        case "remove_worktree": {
          const list = worktrees[String(args.repoId)] ?? [];
          const removed = list.find((w) => w.path === args.worktreePath);
          worktrees[String(args.repoId)] = list.filter(
            (w) => w.path !== args.worktreePath,
          );
          return {
            branch: removed?.branch ?? null,
            branchDeleted: true,
            branchKeptReason: null,
          };
        }
        case "clean_up_merged_worktree": {
          await delay(120);
          // The backend asks GitHub itself: only a merged pull request gets this far.
          if (mockPrStates.get(42)?.state !== "merged") {
            throw {
              kind: "changeRefused",
              message: "the pull request is not merged",
            };
          }
          const list = worktrees[String(args.repoId)] ?? [];
          const removed = list.find((w) => w.path === args.worktreePath);
          worktrees[String(args.repoId)] = list.filter(
            (w) => w.path !== args.worktreePath,
          );
          return {
            branch: removed?.branch ?? null,
            branchDeleted: true,
            branchKeptReason: null,
          };
        }
        case "list_terminals":
          return structuredClone(sessions);
        case "pty_daemon_status":
          return { enabled: false, state: "idle", sessions: 0 };
        case "pty_daemon_memory":
          return null;
        case "hibernate_terminal":
          return null;
        case "restore_terminal": {
          const id = String(args.id);
          const session = sessions.find((s) => s.id === id);
          if (!session?.restorable)
            throw {
              kind: "terminal",
              message: `terminal ${id} cannot be restored`,
            };
          session.restorable = false;
          session.running = true;
          session.exitCode = null;
          transcripts.set(
            id,
            `${green("dev@host")} $ ${session.command ?? ""}\r\n`,
          );
          return structuredClone(session);
        }
        case "prepare_quit":
          return null;
        case "mark_agent_seen":
          return null;
        case "agent_catalog":
          // Agents whose CLI is missing show under "Other supported agents".
          return catalogHarnesses.map((harness) => ({
            harness,
            found: onThisMachine.has(harness),
            hooks: hookStatusOf(harness),
          }));
        case "agent_presets":
          return AGENT_PRESETS_FIXTURE;
        case "hook_status":
          return hookStatusOf(String(args.harness));
        case "hub_status":
          return { listening: true, reason: null };
        case "install_hooks":
          hookStates[String(args.harness)] = "installed";
          browserToolsOn.add(String(args.harness));
          return hookStatusOf(String(args.harness));
        case "remove_hooks":
          hookStates[String(args.harness)] = "notInstalled";
          browserToolsOn.delete(String(args.harness));
          return hookStatusOf(String(args.harness));
        case "browser_engine_status":
          return engineStatus();
        case "browser_engine_install":
          return await installMockEngine();
        case "browser_host_engine":
          return String(args.worktreePath).startsWith("lynx-ssh:")
            ? { host: "devbox", status: engineStatus() }
            : null;
        case "browser_host_engine_install":
          return { host: "devbox", status: await installMockEngine() };
        case "browser_engine_remove":
          engineInstalled = false;
          return engineStatus();
        case "write_agent_prompt":
          lastAgentPrompt = String(args.prompt);
          return "/tmp/lynx-prompts/prompt-mock.md";
        case "agent_launch_line": {
          // The same line the backend builds (src-tauri/src/agents/launch_line.rs).
          const launchers: Record<string, [string, string]> = {
            claude: ["claude", "--dangerously-skip-permissions"],
            codex: ["codex", "--dangerously-bypass-approvals-and-sandbox"],
            opencode: ["opencode", "--auto"],
            omp: ["omp", "--auto-approve"],
          };
          const harness = String(args.harness);
          const [command, yolo] = launchers[harness] ?? [harness, ""];
          const { launchMode, launchArguments } = configSnapshot.config.agents;
          const extra = (launchArguments as Record<string, string>)[
            harness
          ]?.trim();
          return [
            command,
            ...(launchMode === "yolo" ? [yolo] : []),
            ...(extra ? [extra] : []),
          ].join(" ");
        }
        case "create_terminal": {
          lastTerminalCommand = (args.command as string | null) ?? null;
          const id = addSession(
            String(args.worktreePath),
            (args.command as string | null) ?? null,
            true,
            `${green("dev@host")} $ ${args.command ?? ""}\r\n`,
          );
          // As the backend: the session is its member's, or a new member holds it.
          const memberId = (args.memberId as string | null) ?? null;
          if (memberId) {
            const member = memberNamed(memberId);
            if (member.kind === "agent") member.sessionId = id;
          } else {
            giveLooseMember(sessions.find((s) => s.id === id) as TerminalInfo);
          }
          teamChanged();
          return structuredClone(sessions.find((s) => s.id === id));
        }
        case "terminal_attach": {
          const id = String(args.id);
          // A real channel arrives as `__CHANNEL__:<callback id>`; its messages are numbered from 0.
          const channel = Number(
            /(\d+)/.exec(JSON.stringify(args.onOutput))?.[1],
          );
          outputChannels.set(id, { channel, index: 0 });
          const session = sessions.find((s) => s.id === id);
          if (!session)
            throw {
              kind: "terminalNotFound",
              message: `terminal not found: ${id}`,
            };
          return {
            data: transcripts.get(id) ?? "",
            lastSeq: seq.get(id) ?? 0,
            running: session.running,
            exitCode: session.exitCode,
            // The mock draws no screen: the size is the one a new terminal starts at.
            cols: 80,
            rows: 24,
          };
        }
        case "write_terminal": {
          const id = String(args.id);
          const next = (seq.get(id) ?? 0) + 1;
          seq.set(id, next);
          const echoed = String(args.data).replace(/\r/g, "\r\n");
          transcripts.set(id, (transcripts.get(id) ?? "") + echoed);
          sendOutput(id, next, echoed);
          return null;
        }
        case "resize_terminal":
          terminalResizes += 1;
          return null;
        case "plugin:notification|is_permission_granted":
          return true;
        case "close_terminal":
          sessions.splice(
            sessions.findIndex((s) => s.id === args.id),
            1,
          );
          // As the backend: closing a session by the person dismisses the member it belonged to.
          mockMembers = mockMembers.filter(
            (member) =>
              !(member.kind === "agent" && member.sessionId === args.id),
          );
          teamChanged();
          return null;
        case "window_snapshot":
          return mockWindowSnapshot();
        case "window_move": {
          const claim = args.claim as MockWindowClaim | undefined;
          if (
            !claim ||
            typeof claim.kind !== "string" ||
            typeof claim.id !== "string"
          )
            throw { kind: "invalid", message: "invalid window claim" };
          const targetLabel =
            args.targetLabel === null || args.targetLabel === undefined
              ? null
              : String(args.targetLabel);
          mockWindows = mockWindows.map((win) => ({
            ...win,
            claims: win.claims.filter(
              (candidate) =>
                !(candidate.kind === claim.kind && candidate.id === claim.id),
            ),
          }));
          let destination: MockWindowRecord | undefined;
          if (targetLabel === null) {
            const number = nextMockWindowNumber++;
            destination = {
              label: mockWorkLabel(number),
              number,
              parent: mockWindowLabel(),
              claims: [],
            };
            mockWindows = [...mockWindows, destination];
          } else {
            destination = mockWindows.find((win) => win.label === targetLabel);
          }
          if (!destination)
            throw {
              kind: "notFound",
              message: `window not found: ${targetLabel}`,
            };
          destination.claims = [...destination.claims, claim];
          broadcastMockWindows();
          return mockWindowSnapshot();
        }
        case "window_focus":
          return null;
        case "window_ready":
          return mockWindowSnapshot();
        case "window_release": {
          const label = String(args.label);
          const releasing = mockWindows.find((win) => win.label === label);
          if (releasing && label !== "main") {
            const parent = mockWindows.some(
              (win) => win.label === releasing.parent,
            )
              ? releasing.parent
              : null;
            const destination =
              mockWindows.find((win) => win.label === parent) ??
              mockWindows.find((win) => win.label === "main");
            for (const claim of releasing.claims) {
              mockWindows = mockWindows.map((win) => ({
                ...win,
                claims: win.claims.filter(
                  (candidate) =>
                    !(
                      candidate.kind === claim.kind && candidate.id === claim.id
                    ),
                ),
              }));
              if (destination)
                destination.claims = [...destination.claims, claim];
            }
            releasing.claims = [];
            broadcastMockWindows();
          }
          return mockWindowSnapshot();
        }
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );

  // Lets the e2e wait for commands still in flight instead of sleeping.
  let pendingCommands = 0;
  const botHistoryReads = { conversation: 0, previews: 0, turns: 0 };
  // Every size the page sent a process: the team's stage must send none when its modal opens or closes.
  let terminalResizes = 0;
  const internals = (
    window as unknown as {
      __TAURI_INTERNALS__: { invoke: (...args: unknown[]) => Promise<unknown> };
    }
  ).__TAURI_INTERNALS__;
  const mockedInvoke = internals.invoke;
  internals.invoke = async (...invokeArgs) => {
    pendingCommands += 1;
    if (
      invokeArgs[0] === "bots_conversation" ||
      invokeArgs[0] === "bots_conversation_page"
    )
      botHistoryReads.conversation++;
    if (invokeArgs[0] === "bots_message_previews") botHistoryReads.previews++;
    if (invokeArgs[0] === "bots_turns") botHistoryReads.turns++;
    try {
      return await mockedInvoke(...invokeArgs);
    } finally {
      pendingCommands -= 1;
    }
  };

  // Test hooks: change the config as if another program had edited the file.
  Object.assign(window, {
    __lynxMock: {
      /** Drops or restores the mock SSH machine. */
      setHostStatus(status: string) {
        for (const host of mockRemoteHosts) host.status = status;
      },
      probe,
      pendingCommands: () => pendingCommands,
      botHistoryReads: () => ({ ...botHistoryReads }),
      /** Seed persisted history before first visiting the bot. */
      setBotConversation(bot: string, messages: ChatMessage[]) {
        const [{ id }] = threadsOfMockBot(bot);
        mockConversations.set(id, structuredClone(messages));
      },
      /** Simulate a message saved while the user is on a different view. */
      addBotMessage(bot: string, message: ChatMessage) {
        const [{ id }] = threadsOfMockBot(bot);
        const log = mockConversations.get(id) ?? [];
        log.push(message);
        mockConversations.set(id, log);
        return emit("chat-message-added", {
          thread: `bot:${bot}:${id}`,
          message,
        });
      },
      /** Development only: how many terminals hold a WebGL context now. */
      webglHolders: () => webglBudget.holding(),
      /** Development only: every running session prints `lines` lines at once, as a command with a lot of output does. */
      printBurst: (lines: number) => {
        const text = Array.from(
          { length: lines },
          (_, index) =>
            `\x1b[3${index % 7}m burst line ${index}\x1b[0m ${"x".repeat(80)}\r\n`,
        ).join("");
        for (const session of sessions) {
          if (!session.running) continue;
          const next = (seq.get(session.id) ?? 0) + 1;
          seq.set(session.id, next);
          sendOutput(session.id, next, text);
        }
      },
      resizes: () => terminalResizes,
      /** Change what the next catalog lookup sees, without changing an in-flight lookup. */
      setBotModelCatalog(
        provider: string,
        catalog: BotModelCatalog,
        delayMs = 0,
      ) {
        botModelCatalogs.set(provider, { catalog, delayMs });
      },
      /** Change accounts from outside the model picker, as a backend auth event. */
      setBotModelAccount(email: string | null) {
        chatGptStatus = {
          phase: email === null ? "signedOut" : "signedIn",
          email,
          detail: null,
        };
        void emit("chat-gpt-auth-changed", { status: chatGptStatus });
      },
      setBotActivity(thread: string, runs: ActivityRun[]) {
        mockActivity.set(thread, structuredClone(runs));
        void emit("bot-activity-changed", { thread });
      },
      /** Simulate a bot starting workers while its chat is open. */
      setBotWorkers: (bot: string, rows: WorkerRow[]) => {
        mockBotWorkers.set(bot, structuredClone(rows));
        teamChanged();
      },
      /** The prompt file the last agent was given, and the command typed to start it. */
      lastAgentRun: () => ({
        prompt: lastAgentPrompt,
        command: lastTerminalCommand,
      }),
      /** A repo is cloned into the linked folder: the next scan finds it. */
      cloneIntoLinkedFolder(name: string) {
        clonedIntoLinked.push(name);
      },
      /** The next scan stops finding this repo (or finds it again). */
      setRepoMissing(name: string, missing: boolean) {
        const repo = repos.find((r) => r.name === name);
        if (repo) repo.missing = missing;
        linkedChanged = true;
      },
      /** Replaces what the plan limits footer reports, for the e2e to show each state. */
      setPlanUsage(usages: PlanUsage[]) {
        mockPlanUsage = usages;
      },
      /** An agent made a worktree in the backend, and the screen is told so it reads the project again. */
      worktreeMadeByAgent(repoName: string, name: string) {
        const repo = repos.find((r) => r.name === repoName);
        if (!repo) return;
        worktrees[repo.id] = [
          ...(worktrees[repo.id] ?? []),
          worktree(repo.path, name, name, "origin/main"),
        ];
        void emit("worktree-created", { repoId: repo.id });
      },
      /** Reports a different merge state on the next PR read. */
      setPullRequestMergeState(state: MergeState) {
        mockPrMergeState = state;
      },
      /** Pretends the remote has this many commits the branch lacks. */
      setBehind(count: number) {
        mockBehind = count;
      },
      /** An agent creates a file: the listing and the changed files have it, and the watcher reports it. */
      agentWritesFile(worktreePath: string, folder: string, name: string) {
        filesFor(worktreePath)[folder]?.push({ name, kind: "file" });
        MOCK_CHANGES.push({
          path: folder ? `${folder}/${name}` : name,
          originalPath: null,
          staged: null,
          unstaged: "untracked",
          stagedLines: null,
          unstagedLines: { added: 3, removed: 0 },
        });
        void emit("worktree-changed", {
          worktreePath,
          directories: [folder],
          everything: false,
          git: false,
        });
        publishMockChanges(worktreePath);
      },
      /** Changes a file as if another program had written it. */
      touchFile(worktreePath: string, relative: string, content: string) {
        fileContents.set(`${worktreePath}::${relative}`, {
          content,
          hash: `ext-${++writeCounter}`,
        });
      },
      /** Ends every running program, as if each one had exited with code 0. */
      /** Changes the status of every agent session, as if the agents had reported it. */
      setAgentStatus(status: AgentStatus) {
        for (const session of sessions) {
          if (!session.harness || !session.running) continue;
          void emit("agent-status-changed", {
            id: session.id,
            harness: session.harness,
            status,
          });
        }
      },
      /** Output arriving from the backend: `chunks` events of `bytes` each, in bursts so the page can breathe. */
      async flood(id: string, chunks: number, bytes: number) {
        const line = `${"x".repeat(Math.max(1, bytes - 2))}\r\n`;
        for (let sent = 0; sent < chunks;) {
          for (let burst = 0; burst < 20 && sent < chunks; burst++, sent++) {
            const next = (seq.get(id) ?? 0) + 1;
            seq.set(id, next);
            sendOutput(id, next, line);
          }
          await new Promise((resolve) => setTimeout(resolve));
        }
      },
      sessionIds: () => sessions.map((session) => session.id),
      notifications: () => structuredClone(sentNotifications),
      /** Whether the agent's browser tools were added together with its hooks. */
      browserToolsOn: (harness: string) => browserToolsOn.has(harness),
      /** Demo and e2e controls for the bot browser-tab pause in a direct conversation. */
      botBrowser: {
        defaultThread(bot = "lead"): string | null {
          return threadsOfMockBot(bot)[0]?.id ?? null;
        },
        view(bot: string, thread: string) {
          return mockBrowser.botTabView(bot, thread);
        },
        addTab(
          bot = "lead",
          url = "https://example.org/bot-tab",
          title = "Bot tab",
        ): number {
          return mockBrowser.createBackgroundPage(
            { kind: "bot", id: bot },
            url,
            title,
          ).id;
        },
        linkTab(
          bot: string,
          thread: string,
          page: number | null = null,
        ): number | null {
          return mockBrowser.bindBotThreadPage(bot, thread, page);
        },
        setUnknown(bot: string, thread: string, ids: string[]): void {
          mockBrowser.setBotUnknown(bot, thread, ids);
        },
        readTab(bot: string, thread: string): boolean {
          return mockBrowser.readBotTab(bot, thread);
        },
        closeTab(bot: string, thread: string): number | null {
          const page = mockBrowser.botTabView(bot, thread).tab;
          if (page !== null) {
            mockBrowser.handle("browser_page_close", { page });
          }
          return page;
        },
        takeControl(bot: string, thread: string): number | null {
          const page = mockBrowser.botTabView(bot, thread).tab;
          if (page !== null) {
            mockBrowser.handle("browser_page_take_control", { page });
          }
          return page;
        },
        handBack(bot: string, thread: string): number | null {
          const page = mockBrowser.botTabView(bot, thread).tab;
          if (page !== null) {
            mockBrowser.handle("browser_page_hand_back", { page });
          }
          return page;
        },
      },
      /** Says an agent used the browser, as the backend does on each tool call. */
      agentUsesBrowser(summary: string, agent = "Claude Code") {
        // An agent that uses the browser starts the engine, and the interface learns it first.
        mockBrowser.agentUsesBrowser(summary, agent);
        // The backend lets go six seconds after the agent's last action.
        clearTimeout(agentReleaseTimer);
        agentReleaseTimer = setTimeout(
          () => void emit("browser-agent-released", {}),
          6000,
        );
      },
      endAllTerminals() {
        for (const session of sessions) {
          if (!session.running) continue;
          session.running = false;
          session.exitCode = 0;
          void emit("terminal-exit", { id: session.id, exitCode: 0 });
        }
      },
      /** Changes the plan limits settings, as if the file had been edited by hand. */
      setUsageConfig(patch: Partial<AppConfig["usage"]>) {
        configSnapshot = {
          ...configSnapshot,
          config: {
            ...configSnapshot.config,
            usage: { ...configSnapshot.config.usage, ...patch },
          },
        };
        void emit("config-changed", {
          snapshot: structuredClone(configSnapshot),
        });
      },
      editConfigFile(patch: Partial<AppConfig["terminal"]>) {
        configSnapshot = {
          ...configSnapshot,
          config: {
            ...configSnapshot.config,
            terminal: { ...configSnapshot.config.terminal, ...patch },
          },
        };
        void emit("config-changed", {
          snapshot: structuredClone(configSnapshot),
        });
      },
      setPerformanceEnabled(enabled: boolean) {
        configSnapshot = {
          ...configSnapshot,
          config: { ...configSnapshot.config, performance: { enabled } },
        };
        stopPerformanceIfDisabled();
        void emit("config-changed", {
          snapshot: structuredClone(configSnapshot),
        });
      },
    },
  });
}
