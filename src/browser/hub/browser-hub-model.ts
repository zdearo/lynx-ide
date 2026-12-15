import type {
  BotSummary,
  BrowserInstanceInfo,
  BrowserTabState,
  Repo,
  WorktreeInfo,
} from "@/bindings";
import { browserHubCopy } from "@/ui-copy/browser-hub";
import { worktreeLabel } from "@/workspace/worktrees/worktree-label";

type BrowserTab = BrowserInstanceInfo["tabs"][number];
type InstanceOwner = BrowserInstanceInfo["owner"];

const copy = browserHubCopy.browserHub;

export const DEFAULT_BROWSER_PROFILE_ID = "default";
export const TEMPORARY_BROWSER_PROFILE_ID = "temporary";

const RESERVED_PROFILE_IDS = new Set([
  DEFAULT_BROWSER_PROFILE_ID,
  TEMPORARY_BROWSER_PROFILE_ID,
]);

export type BrowserProfileChoice = "default" | "temporary" | "named";
export type NamedProfileProblem = "empty" | "invalid" | "reserved";

/** Mirrors normalize_profile_id in Rust and refuses the ids that mean Default and Temporary. */
export function namedProfileProblem(raw: string): NamedProfileProblem | null {
  const value = raw.trim();
  if (value === "") return "empty";
  if (
    value === "." ||
    value === ".." ||
    [...value].length > 64 ||
    !/^[a-z0-9._-]+$/.test(value)
  ) {
    return "invalid";
  }
  if (RESERVED_PROFILE_IDS.has(value)) return "reserved";
  return null;
}

export type BrowserHubFilter =
  "all" | "personal" | "projects" | "agents" | "bots";

export type OwnerKind = "personal" | "workspace" | "bot";

export type BrowserCardStatusKind =
  "loading" | "error" | "working" | "open" | "detached" | "saved";

export interface BrowserCardStatus {
  kind: BrowserCardStatusKind;
  agent: string | null;
  agentPage: boolean;
  holderPerson: boolean;
}

export interface BrowserHubContext {
  repos: readonly Repo[];
  worktrees: Record<string, WorktreeInfo[]>;
  bots: readonly BotSummary[] | null;
}

export interface BrowserHubOwnerView {
  kind: OwnerKind;
  groupKey: string;
  groupTitle: string;
  ownerLabel: string;
  worktreePath: string | null;
  botId: string | null;
  revealPath: string | null;
}

export interface BrowserHubTabItem {
  id: string;
  title: string;
  host: string;
  selected: boolean;
  agentPage: boolean;
  detached: boolean;
  restored: boolean;
  /** Some worker's session created this tab. */
  workerOwned: boolean;
  /** The members this tab is shared with right now. */
  sharedCount: number;
}

export interface BrowserHubCardInfo {
  instance: BrowserInstanceInfo;
  selectedTab: BrowserTab | null;
  selectedState: BrowserTabState | null;
  selectedTabTitle: string;
  selectedUrl: string;
  status: BrowserCardStatus;
  owner: BrowserHubOwnerView;
  tabs: BrowserHubTabItem[];
  /** The tab a search matched alone, when it is not the selected one. */
  directTabId: string | null;
}

export interface BrowserHubGroup {
  key: string;
  kind: OwnerKind;
  title: string;
  items: BrowserHubCardInfo[];
}

export interface BrowserWorktreeOption {
  path: string;
  projectName: string;
  label: string;
}

interface WorktreeLookupEntry {
  projectName: string;
  label: string;
  worktree: WorktreeInfo;
}

export function ownerKindOf(owner: InstanceOwner): OwnerKind {
  const kind: string = owner.kind;
  if (kind === "workspace") return "workspace";
  if (kind === "bot") return "bot";
  return "personal";
}

export function ownerWorktreePath(
  instance: BrowserInstanceInfo,
): string | null {
  const owner = instance.owner;
  if (owner.kind !== "workspace" || owner.worktreePath === "") return null;
  return owner.worktreePath;
}

export function ownerBotId(instance: BrowserInstanceInfo): string | null {
  const owner = instance.owner;
  if (owner.kind !== "bot" || owner.id === "") return null;
  return owner.id;
}

export function sortedInstanceTabs(
  instance: BrowserInstanceInfo,
): BrowserTab[] {
  return [...instance.tabs].sort(
    (a, b) => a.position - b.position || a.id.localeCompare(b.id),
  );
}

export function selectedInstanceTab(
  instance: BrowserInstanceInfo,
): BrowserTab | null {
  const tabs = sortedInstanceTabs(instance);
  if (instance.selectedTabId !== null) {
    const match = tabs.find((tab) => tab.id === instance.selectedTabId);
    if (match) return match;
  }
  return tabs.find((tab) => tab.selected) ?? tabs[0] ?? null;
}

export function selectedInstanceState(
  instance: BrowserInstanceInfo,
  states: Readonly<Record<string, BrowserTabState | undefined>>,
): BrowserTabState | null {
  const tab = selectedInstanceTab(instance);
  if (!tab) return null;
  const state = states[tab.id];
  if (state === undefined) return null;
  if (state.instanceId !== instance.id || state.tabId !== tab.id) return null;
  return state;
}

export function instanceHasAgent(
  instance: BrowserInstanceInfo,
  states: Readonly<Record<string, BrowserTabState | undefined>>,
): boolean {
  if (instance.agentTabId !== null) return true;
  for (const tab of instance.tabs) {
    if (tab.agentPage) return true;
    const state = states[tab.id];
    if (
      state !== undefined &&
      state.instanceId === instance.id &&
      (state.agentPage ||
        state.agent !== null ||
        state.ownerSessionId != null ||
        (state.sharedMemberIds?.length ?? 0) > 0)
    ) {
      return true;
    }
  }
  return false;
}

export function matchesBrowserFilter(
  instance: BrowserInstanceInfo,
  states: Readonly<Record<string, BrowserTabState | undefined>>,
  filter: BrowserHubFilter,
): boolean {
  if (filter === "all") return true;
  const kind = ownerKindOf(instance.owner);
  if (kind === "personal") return filter === "personal";
  if (kind === "bot") return filter === "bots";
  if (filter === "projects") return true;
  return filter === "agents" && instanceHasAgent(instance, states);
}

export function cardStatusOf(
  instance: BrowserInstanceInfo,
  tab: BrowserTab | null,
  state: BrowserTabState | null,
): BrowserCardStatus {
  const agent = state?.agent ?? null;
  const agentPage =
    state?.agentPage === true ||
    tab?.agentPage === true ||
    (tab !== null && instance.agentTabId === tab.id);
  const holderPerson = state?.holder === "person";
  if (state !== null) {
    if (state.error !== null && state.error !== "") {
      return { kind: "error", agent, agentPage, holderPerson };
    }
    if (state.loading) {
      return { kind: "loading", agent, agentPage, holderPerson };
    }
    if (state.detached) {
      return { kind: "detached", agent, agentPage, holderPerson };
    }
    if (!state.open || state.page === null) {
      return { kind: "saved", agent, agentPage, holderPerson };
    }
    if (state.agent !== null && state.agent !== "") {
      return { kind: "working", agent, agentPage, holderPerson };
    }
    return { kind: "open", agent, agentPage, holderPerson };
  }
  if (tab !== null && tab.page !== null) {
    return { kind: "open", agent: null, agentPage, holderPerson };
  }
  return { kind: "saved", agent: null, agentPage, holderPerson };
}

function basenameOf(path: string): string {
  const parts = path.split(/[\\/]/).filter((part) => part !== "");
  return parts[parts.length - 1] ?? path;
}

function buildWorktreeLookup(
  context: BrowserHubContext,
): Map<string, WorktreeLookupEntry> {
  const lookup = new Map<string, WorktreeLookupEntry>();
  for (const repo of context.repos) {
    if (repo.missing) continue;
    for (const worktree of context.worktrees[repo.id] ?? []) {
      if (worktree.prunable) continue;
      lookup.set(worktree.path, {
        projectName: repo.name,
        label: worktreeLabel(worktree).text,
        worktree,
      });
    }
  }
  return lookup;
}

function ownerViewOf(
  instance: BrowserInstanceInfo,
  worktrees: Map<string, WorktreeLookupEntry>,
  bots: Map<string, BotSummary>,
): BrowserHubOwnerView {
  const kind = ownerKindOf(instance.owner);
  if (kind === "personal") {
    return {
      kind,
      groupKey: "personal",
      groupTitle: copy.groups.personal,
      ownerLabel: copy.owners.personal,
      worktreePath: null,
      botId: null,
      revealPath: null,
    };
  }
  if (kind === "bot") {
    const botId = ownerBotId(instance) ?? "";
    const name = bots.get(botId)?.name ?? botId;
    const title = copy.groups.bot(name);
    return {
      kind,
      groupKey: `bot:${botId}`,
      groupTitle: title,
      ownerLabel: name ? copy.owners.botWith(name) : copy.owners.bot,
      worktreePath: null,
      botId,
      revealPath: null,
    };
  }
  const worktreePath = ownerWorktreePath(instance);
  const entry = worktreePath ? worktrees.get(worktreePath) : undefined;
  const projectName =
    entry?.projectName ??
    (worktreePath ? basenameOf(worktreePath) : copy.owners.workspace);
  const worktreeName = entry?.label ?? null;
  const groupTitle = copy.groups.workspace(
    projectName,
    entry && !entry.worktree.isMain ? worktreeName : null,
  );
  return {
    kind,
    groupKey: `workspace:${worktreePath ?? ""}`,
    groupTitle,
    ownerLabel: worktreePath
      ? copy.owners.workspaceWith(projectName)
      : copy.owners.workspace,
    worktreePath,
    botId: null,
    revealPath: worktreePath,
  };
}

export function browserOwnerView(
  instance: BrowserInstanceInfo,
  context: BrowserHubContext,
): BrowserHubOwnerView {
  const worktrees = buildWorktreeLookup(context);
  const bots = new Map((context.bots ?? []).map((bot) => [bot.id, bot]));
  return ownerViewOf(instance, worktrees, bots);
}

function searchTerms(query: string): string[] {
  return query
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter((term) => term !== "");
}

function stateForTab(
  instance: BrowserInstanceInfo,
  tab: BrowserTab,
  states: Readonly<Record<string, BrowserTabState | undefined>>,
): BrowserTabState | null {
  const state = states[tab.id];
  if (
    state === undefined ||
    state.instanceId !== instance.id ||
    state.tabId !== tab.id
  ) {
    return null;
  }
  return state;
}

export function browserTabItems(
  instance: BrowserInstanceInfo,
  states: Readonly<Record<string, BrowserTabState | undefined>>,
): BrowserHubTabItem[] {
  const selectedId = selectedInstanceTab(instance)?.id ?? null;
  return sortedInstanceTabs(instance).map((tab) => {
    const state = stateForTab(instance, tab, states);
    const title =
      displayTitle(state?.title ?? "") ||
      displayTitle(tab.title) ||
      copy.card.untitledTab;
    const host = displayHost(state?.url || tab.url);
    return {
      id: tab.id,
      title,
      host,
      selected: tab.id === selectedId,
      agentPage:
        state?.agentPage === true ||
        tab.agentPage === true ||
        instance.agentTabId === tab.id,
      detached: state?.detached === true,
      restored:
        state !== null ? !state.open || state.page === null : tab.page === null,
      workerOwned: state?.ownerSessionId != null,
      sharedCount: state?.sharedMemberIds?.length ?? 0,
    };
  });
}

function tabSearchHaystack(
  instance: BrowserInstanceInfo,
  tab: BrowserTab,
  states: Readonly<Record<string, BrowserTabState | undefined>>,
): string {
  const state = stateForTab(instance, tab, states);
  return [
    displayTitle(state?.title ?? ""),
    displayTitle(tab.title),
    displayUrl(state?.url ?? ""),
    displayUrl(tab.url),
    displayHost(state?.url || tab.url),
  ]
    .join("\n")
    .toLowerCase();
}

function directTabForQuery(
  instance: BrowserInstanceInfo,
  states: Readonly<Record<string, BrowserTabState | undefined>>,
  selectedTabId: string | null,
  query: string,
): string | null {
  const terms = searchTerms(query);
  if (terms.length === 0) return null;
  const matches = sortedInstanceTabs(instance).filter((tab) => {
    const haystack = tabSearchHaystack(instance, tab, states);
    return terms.every((term) => haystack.includes(term));
  });
  if (matches.length !== 1) return null;
  const match = matches[0];
  if (match === undefined || match.id === selectedTabId) return null;
  return match.id;
}

function cardMatchesQuery(
  instance: BrowserInstanceInfo,
  state: BrowserTabState | null,
  owner: BrowserHubOwnerView,
  query: string,
): boolean {
  const terms = searchTerms(query);
  if (terms.length === 0) return true;
  const parts: string[] = [
    displayTitle(instance.title),
    owner.groupTitle,
    owner.ownerLabel,
    owner.worktreePath ?? "",
    owner.botId ?? "",
    instance.profileId,
    displayTitle(state?.title ?? ""),
    displayUrl(state?.url ?? ""),
    state?.agent ?? "",
  ];
  for (const tab of instance.tabs) {
    parts.push(displayTitle(tab.title), displayUrl(tab.url));
  }
  const haystack = parts.join("\n").toLowerCase();
  return terms.every((term) => haystack.includes(term));
}

function compareInstances(
  a: BrowserInstanceInfo,
  b: BrowserInstanceInfo,
): number {
  if (a.updatedAt !== b.updatedAt) return b.updatedAt - a.updatedAt;
  if (a.createdAt !== b.createdAt) return b.createdAt - a.createdAt;
  return a.title.localeCompare(b.title);
}

const GROUP_ORDER: Record<OwnerKind, number> = {
  personal: 0,
  workspace: 1,
  bot: 2,
};

export function buildBrowserGroups(
  instances: readonly BrowserInstanceInfo[],
  states: Readonly<Record<string, BrowserTabState | undefined>>,
  context: BrowserHubContext,
  filter: BrowserHubFilter,
  query: string,
): BrowserHubGroup[] {
  const worktrees = buildWorktreeLookup(context);
  const bots = new Map((context.bots ?? []).map((bot) => [bot.id, bot]));
  const groups = new Map<string, BrowserHubGroup>();

  for (const instance of instances) {
    if (!matchesBrowserFilter(instance, states, filter)) continue;
    const owner = ownerViewOf(instance, worktrees, bots);
    const selectedTab = selectedInstanceTab(instance);
    const selectedState = selectedInstanceState(instance, states);
    if (!cardMatchesQuery(instance, selectedState, owner, query)) continue;
    const selectedTabTitle =
      displayTitle(selectedState?.title ?? "") ||
      displayTitle(selectedTab?.title ?? "") ||
      copy.card.untitledTab;
    const selectedUrl = selectedState?.url || selectedTab?.url || "";
    const card: BrowserHubCardInfo = {
      instance,
      selectedTab,
      selectedState,
      selectedTabTitle,
      selectedUrl,
      status: cardStatusOf(instance, selectedTab, selectedState),
      owner,
      tabs: browserTabItems(instance, states),
      directTabId: directTabForQuery(
        instance,
        states,
        selectedTab?.id ?? null,
        query,
      ),
    };
    const existing = groups.get(owner.groupKey);
    if (existing) {
      existing.items.push(card);
    } else {
      groups.set(owner.groupKey, {
        key: owner.groupKey,
        kind: owner.kind,
        title: owner.groupTitle,
        items: [card],
      });
    }
  }

  const result = [...groups.values()];
  for (const group of result) {
    group.items.sort((a, b) => compareInstances(a.instance, b.instance));
  }
  result.sort((a, b) => {
    const order = GROUP_ORDER[a.kind] - GROUP_ORDER[b.kind];
    return order !== 0 ? order : a.title.localeCompare(b.title);
  });
  return result;
}

export function worktreeOptions(
  repos: readonly Repo[],
  worktrees: Record<string, WorktreeInfo[]>,
): BrowserWorktreeOption[] {
  const options: BrowserWorktreeOption[] = [];
  for (const repo of repos) {
    if (repo.missing) continue;
    for (const worktree of worktrees[repo.id] ?? []) {
      if (worktree.prunable) continue;
      const branch = worktreeLabel(worktree).text;
      options.push({
        path: worktree.path,
        projectName: repo.name,
        label: copy.groups.workspace(
          repo.name,
          worktree.isMain ? null : branch,
        ),
      });
    }
  }
  return options.sort(
    (a, b) =>
      a.projectName.localeCompare(b.projectName) ||
      a.label.localeCompare(b.label),
  );
}

const URL_LIKE_VALUE =
  /^(?:https?:\/\/|data:|about:|blob:|javascript:|file:|view-source:|ftp:\/\/|wss?:\/\/)/i;

function hasControlChars(value: string): boolean {
  for (let index = 0; index < value.length; index += 1) {
    const code = value.charCodeAt(index);
    if (code <= 0x1f || code === 0x7f) return true;
  }
  return false;
}

/** Gallery-safe address: only http(s), without credentials, query or fragment. */
export function displayUrl(url: string): string {
  const trimmed = url.trim();
  if (trimmed === "" || hasControlChars(trimmed)) return "";
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return "";
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return "";
  if (parsed.hostname === "") return "";
  parsed.username = "";
  parsed.password = "";
  parsed.search = "";
  parsed.hash = "";
  return parsed.href;
}

/** Host for the preview bar; empty for anything that is not a safe http(s) address. */
export function displayHost(url: string): string {
  const clean = displayUrl(url);
  if (clean === "") return "";
  try {
    return new URL(clean).host.replace(/^www\./i, "");
  } catch {
    return "";
  }
}

/** Page titles occasionally repeat the address; redact those the same way. */
export function displayTitle(raw: string): string {
  const value = raw.trim();
  if (value === "") return "";
  if (URL_LIKE_VALUE.test(value)) return displayUrl(value);
  return value.replace(/https?:\/\/[^\s]+/gi, (match) => {
    let end = match.length;
    while (end > 0 && /[),.;!?]/.test(match[end - 1] ?? "")) end -= 1;
    const suffix = match.slice(end);
    const clean = displayUrl(match.slice(0, end));
    return clean === "" ? "" : `${clean}${suffix}`;
  });
}
