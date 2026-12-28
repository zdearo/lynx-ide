import {
  ArrowsClockwiseIcon,
  CodeIcon,
  FolderSimpleIcon,
  GaugeIcon,
  GitBranchIcon,
  GlobeIcon,
  HouseIcon,
  LockIcon,
  PaletteIcon,
  PlugsConnectedIcon,
  RobotIcon,
  SlidersIcon,
  SparkleIcon,
  TagIcon,
  TerminalIcon,
  TreeViewIcon,
} from "@phosphor-icons/react";

import type { AppConfig } from "@/bindings";
import type { IconComponent } from "@/components/icons/icon-component";
import { isMacPlatform } from "@/platform-shortcuts";
import { copy } from "@/ui-copy";
import { settingsPageCopy as page } from "@/ui-copy/settings-page";

export type SettingsSectionId = keyof typeof page.sections;

interface SettingsTab {
  id: string;
  label: string;
  icon: IconComponent;
}

interface SettingsSection {
  icon: IconComponent;
  tabs?: readonly SettingsTab[];
}

export const SETTINGS_SECTIONS: Record<SettingsSectionId, SettingsSection> = {
  overview: { icon: HouseIcon },
  terminal: {
    icon: TerminalIcon,
    tabs: [
      {
        id: "appearance",
        label: copy.settings.terminal.tabs.appearance,
        icon: PaletteIcon,
      },
      {
        id: "behavior",
        label: copy.settings.terminal.tabs.behavior,
        icon: SlidersIcon,
      },
    ],
  },
  projects: {
    icon: FolderSimpleIcon,
    tabs: [
      {
        id: "worktrees",
        label: copy.settings.worktrees.title,
        icon: FolderSimpleIcon,
      },
      { id: "git", label: copy.settings.git.title, icon: GitBranchIcon },
    ],
  },
  agents: {
    icon: SparkleIcon,
    tabs: [
      {
        id: "setup",
        label: copy.settings.agents.tabs.setup,
        icon: SparkleIcon,
      },
      { id: "team", label: page.tabs.team, icon: TreeViewIcon },
      { id: "roles", label: copy.settings.roleCatalog.title, icon: TagIcon },
      { id: "limits", label: copy.settings.usage.title, icon: GaugeIcon },
    ],
  },
  bots: { icon: RobotIcon },
  connections: { icon: PlugsConnectedIcon },
  browser: {
    icon: GlobeIcon,
    tabs: [
      { id: "access", label: page.tabs.permissions, icon: LockIcon },
      {
        id: "engine",
        label: copy.settings.browser.engine.label,
        icon: GlobeIcon,
      },
    ],
  },
  system: { icon: SlidersIcon },
  advanced: { icon: CodeIcon },
  updates: { icon: ArrowsClockwiseIcon },
};

export const SETTINGS_GROUPS: readonly {
  label?: string;
  sections: readonly SettingsSectionId[];
}[] = [
  { sections: ["overview"] },
  {
    label: page.workspace,
    sections: [
      "terminal",
      "projects",
      "agents",
      "bots",
      "connections",
      "browser",
    ],
  },
  { label: page.application, sections: ["system", "advanced", "updates"] },
];

export interface SettingsRoute {
  section: SettingsSectionId;
  tab?: string;
}

export interface SettingsTarget extends SettingsRoute {
  id: string;
  label: string;
  keywords: string;
  macOnly?: boolean;
}

export function defaultSettingsRoute(
  section: SettingsSectionId,
): SettingsRoute {
  return { section, tab: SETTINGS_SECTIONS[section].tabs?.[0]?.id };
}

/** Toasts and other entry points may still link to a formerly top-level section. */
export function settingsRouteFromLink(
  link: string | null,
): SettingsRoute | null {
  if (!link) return null;
  switch (link) {
    case "worktrees":
      return { section: "projects", tab: "worktrees" };
    case "git":
      return { section: "projects", tab: "git" };
    case "roles":
      return { section: "agents", tab: "roles" };
    case "orchestration":
      return { section: "agents", tab: "team" };
    case "notifications":
      return defaultSettingsRoute("system");
    default:
      return Object.hasOwn(SETTINGS_SECTIONS, link)
        ? defaultSettingsRoute(link as SettingsSectionId)
        : null;
  }
}

const text = copy.settings;
const t = text.terminal;
const a = text.agents;
const u = text.usage;
const b = text.browser;
const n = text.notifications;
const j = text.bots.jev;
const g = text.git;

function target(
  section: SettingsSectionId,
  tab: string | undefined,
  id: string,
  label: string,
  keywords = "",
): SettingsTarget {
  return { section, tab, id, label, keywords };
}

export const SETTINGS_TARGETS: readonly SettingsTarget[] = [
  target(
    "agents",
    "roles",
    "settings-agent-roles",
    text.roleCatalog.title,
    "startup role agent instructions global project papéis perfis instruções",
  ),
  target(
    "connections",
    undefined,
    "settings-connected-apps",
    page.sections.connections.label,
    "github linear sentry app oauth conectores integrações",
  ),
  target(
    "terminal",
    "appearance",
    "terminal-font-family",
    t.fontFamily.label,
    "typeface nerd font fonte tipografia",
  ),
  target(
    "terminal",
    "appearance",
    "terminal-font-size",
    t.fontSize.label,
    "font-size text size tamanho da fonte letra zoom",
  ),
  target(
    "terminal",
    "appearance",
    "terminal-color-scheme",
    t.colorScheme.label,
    "colors theme background appearance tema cores fundo",
  ),
  target(
    "terminal",
    "appearance",
    "terminal-text-colours",
    t.textColours.label,
    "color ansi foreground cor do texto",
  ),
  target(
    "terminal",
    "behavior",
    "terminal-shell",
    t.shell.label,
    "bash zsh fish shell path programa caminho",
  ),
  target(
    "terminal",
    "behavior",
    "terminal-scrollback",
    t.scrollback.label,
    "lines history histórico linhas scroll",
  ),
  target(
    "terminal",
    "behavior",
    "terminal-copy-on-select",
    t.copyOnSelect.label,
    "clipboard copiar seleção",
  ),
  target(
    "terminal",
    "behavior",
    "terminal-pty-daemon",
    t.ptyDaemon.label,
    "background daemon segundo plano fechar",
  ),
  target(
    "terminal",
    "behavior",
    "terminal-bell",
    t.bell.label,
    "flash visual alerta som",
  ),
  {
    ...target(
      "terminal",
      "behavior",
      "terminal-option-as-meta",
      t.optionAsMeta.label,
      "alt option macos",
    ),
    macOnly: true,
  },
  target(
    "terminal",
    "behavior",
    "terminal-close-on-exit",
    t.closeOnExit.label,
    "close tab fechar aba",
  ),
  target(
    "terminal",
    "behavior",
    "terminal-confirm-close",
    t.confirmClose.label,
    "confirm terminal exit confirmar encerrar",
  ),
  target(
    "projects",
    "worktrees",
    "worktrees-directory",
    text.worktrees.directory.label,
    "path location pasta dos worktrees diretório repositório",
  ),
  target(
    "projects",
    "git",
    "git-commit-agent",
    g.agent.label,
    "git commit mensagem agente",
  ),
  target(
    "projects",
    "git",
    "git-commit-style",
    g.style.label,
    "git commit padrão",
  ),
  target(
    "projects",
    "git",
    "git-commit-instructions",
    g.instructions.label,
    "commit rules instruções mensagem",
  ),
  target(
    "agents",
    "setup",
    "agents-launch-mode",
    a.launchMode.label,
    "manual yolo permissions modo permissões",
  ),
  ...(["claude", "codex", "opencode", "omp"] as const).map((agent) =>
    target(
      "agents",
      "setup",
      `agent-${agent}`,
      a.harnesses[agent].name,
      "cli hooks detect setup installed detectar não encontrado",
    ),
  ),
  target(
    "agents",
    "team",
    "orchestration-enabled",
    text.orchestration.enabled.label,
    "orchestration workflow equipe coordenação orquestração",
  ),
  target(
    "agents",
    "team",
    "orchestration-release",
    text.orchestration.release.label,
    "close worker terminal",
  ),
  target(
    "agents",
    "limits",
    "usage-visible",
    u.title,
    "footer status bar plan usage cota limites plano",
  ),
  target(
    "agents",
    "limits",
    "usage-show-names",
    u.showNames.label,
    "footer plans name",
  ),
  target(
    "agents",
    "limits",
    "usage-display",
    u.display.label,
    "used left percentages porcentagem",
  ),
  target(
    "agents",
    "limits",
    "usage-layout",
    u.layout.label,
    "compact detailed",
  ),
  target(
    "agents",
    "limits",
    "usage-warn-at",
    u.warnAt.label,
    "warning threshold limite alerta",
  ),
  target(
    "agents",
    "limits",
    "usage-critical-at",
    u.criticalAt.label,
    "critical threshold limite crítico",
  ),
  target(
    "bots",
    undefined,
    "bots-chatgpt-enabled",
    text.bots.enabled.label,
    "login ChatGPT provider account conta acesso",
  ),
  target(
    "bots",
    undefined,
    "bots-memory-capture",
    text.bots.memory.label,
    "bot memory memória conversas",
  ),
  target(
    "bots",
    undefined,
    "bots-decider-enabled",
    j.enabled.label,
    "jev model routing decision",
  ),
  target(
    "browser",
    "access",
    "browser-agent-access",
    b.access.label,
    "permission read only full control navegador autorização permissão acesso",
  ),
  target(
    "browser",
    "access",
    "browser-allowed-sites",
    b.sites.label,
    "websites domains allowlist domínios lista",
  ),
  target(
    "browser",
    "access",
    "browser-agent-evaluate",
    b.extras.evaluate.label,
    "javascript script scripts eval evaluate run avaliação executar",
  ),
  target(
    "browser",
    "access",
    "browser-agent-upload",
    b.extras.upload.label,
    "upload file files enviar arquivo arquivos",
  ),
  target(
    "browser",
    "access",
    "browser-agent-download",
    b.extras.download.label,
    "download file files baixar arquivo arquivos",
  ),
  target(
    "browser",
    "engine",
    "browser-engine-label",
    b.engine.label,
    "install download engine motor navegador",
  ),
  target(
    "system",
    undefined,
    "layout-mode",
    text.layout.label,
    "layout chat canvas visão conversa",
  ),
  target(
    "system",
    undefined,
    "notifications-done",
    n.done.label,
    "end done notificação terminou",
  ),
  target(
    "system",
    undefined,
    "notifications-needs-you",
    n.needsYou.label,
    "permission approval notificação resposta",
  ),
  target(
    "system",
    undefined,
    "notifications-update",
    n.update.label,
    "release notificação atualização",
  ),
  target(
    "updates",
    undefined,
    "updates-automatic",
    text.updates.automatic.label,
    "automatic updates updates atualização versão",
  ),
  target(
    "advanced",
    undefined,
    "settings-performance",
    text.performance.label,
    "diagnostics profile lag freeze slowdown desempenho captura travamento lentidão",
  ),
  target(
    "advanced",
    undefined,
    "settings-config-file",
    text.file.label,
    "configuration config.json path arquivo diretório",
  ),
];

function normalized(value: string) {
  return value.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().trim();
}

export function findSettings(
  query: string,
  mac = isMacPlatform(),
): SettingsTarget[] {
  const needle = normalized(query);
  if (!needle) return [];
  const words = needle.split(/\s+/);
  return SETTINGS_TARGETS.flatMap((candidate) => {
    if (candidate.macOnly && !mac) return [];
    const label = normalized(candidate.label);
    const section = normalized(page.sections[candidate.section].label);
    const tab = normalized(
      SETTINGS_SECTIONS[candidate.section].tabs?.find(
        (item) => item.id === candidate.tab,
      )?.label ?? "",
    );
    const searchable = normalized(
      `${label} ${section} ${tab} ${candidate.keywords}`,
    );
    if (!words.every((word) => searchable.includes(word))) return [];
    const rank =
      label === needle
        ? 0
        : label.startsWith(needle)
          ? 1
          : label.includes(needle)
            ? 2
            : normalized(candidate.keywords).includes(needle)
              ? 3
              : 4;
    return [{ candidate, rank }];
  })
    .sort((a, b) => a.rank - b.rank)
    .map(({ candidate }) => candidate);
}

/** Safe summaries for search only: not paths, account identities, instructions, or keys. */
export function settingValue(
  id: string,
  config: AppConfig | undefined,
): string | undefined {
  if (!config) return undefined;
  const {
    terminal,
    worktrees,
    agents,
    git,
    orchestration,
    usage,
    bots,
    browser,
    notifications,
    updates,
  } = config;
  const toggle = (on: boolean) => (on ? page.enabled : page.disabled);
  switch (id) {
    case "terminal-font-family":
      return terminal.fontFamily ?? t.fontFamily.bundled;
    case "terminal-font-size":
      return `${terminal.fontSize} px`;
    case "terminal-shell":
      return terminal.shell ? t.shell.custom : t.shell.login;
    case "terminal-scrollback":
      return new Intl.NumberFormat().format(terminal.scrollback);
    case "terminal-color-scheme":
      return t.themes[terminal.colorScheme];
    case "terminal-text-colours":
      return terminal.textColorScheme
        ? t.themes[terminal.textColorScheme]
        : t.textColours.sameAsTheme;
    case "terminal-bell":
      return t.bell[terminal.bell];
    case "terminal-copy-on-select":
      return toggle(terminal.copyOnSelect);
    case "terminal-pty-daemon":
      return toggle(terminal.ptyDaemon);
    case "terminal-option-as-meta":
      return toggle(terminal.macOptionIsMeta);
    case "terminal-close-on-exit":
      return toggle(terminal.closeOnExit);
    case "terminal-confirm-close":
      return toggle(terminal.confirmClose);
    case "worktrees-directory":
      return worktrees.directory ? page.customPath : page.defaultPath;
    case "git-commit-agent":
      return g.agent[git.commitMessageAgent];
    case "git-commit-style":
      return g.style[git.commitMessageStyle];
    case "agents-launch-mode":
      return a.launchMode[agents.launchMode];
    case "orchestration-enabled":
      return toggle(orchestration.enabled);
    case "orchestration-release":
      return toggle(orchestration.releaseFinishedWorkers);
    case "usage-visible":
      return toggle(usage.visible);
    case "usage-show-names":
      return toggle(usage.showNames);
    case "usage-display":
      return u.display[usage.display];
    case "usage-layout":
      return u.layout[usage.layout];
    case "usage-warn-at":
      return `${usage.warnAt}%`;
    case "usage-critical-at":
      return `${usage.criticalAt}%`;
    case "bots-chatgpt-enabled":
      return toggle(bots.chatgpt.enabled);
    case "bots-memory-capture":
      return toggle(bots.memory.capture);
    case "bots-decider-enabled":
      return toggle(bots.decider.enabled);
    case "browser-agent-access":
      return b.access[browser.agentAccess];
    case "browser-allowed-sites":
      return browser.allowedSites.length
        ? page.sites(browser.allowedSites.length)
        : page.unrestricted;
    case "browser-agent-evaluate":
      return toggle(browser.agentEvaluate);
    case "browser-agent-upload":
      return toggle(browser.agentUpload);
    case "browser-agent-download":
      return toggle(browser.agentDownload);
    case "layout-mode":
      return config.layout.mode === "chat"
        ? text.layout.chat
        : text.layout.canvas;
    case "notifications-done":
      return toggle(notifications.onDone);
    case "notifications-needs-you":
      return toggle(notifications.onNeedsYou);
    case "notifications-update":
      return toggle(notifications.onUpdate);
    case "updates-automatic":
      return toggle(updates.checkAutomatically);
    default:
      return undefined;
  }
}
