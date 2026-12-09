import {
  ArrowsClockwiseIcon,
  CaretRightIcon,
  CopyIcon,
  FolderSimpleIcon,
  LockIcon,
  SparkleIcon,
  TerminalIcon,
} from "@phosphor-icons/react";

import { useAgentCatalogStore } from "@/agents/agent-catalog-store";
import type { IconComponent } from "@/components/icons/icon-component";
import { Button } from "@/components/ui/button";
import { useConfigStore } from "@/config/config-store";
import { AgentsSettings } from "@/settings/AgentsSettings";
import { BotsSettings } from "@/settings/BotsSettings";
import { BrowserSettings, EngineSetting } from "@/settings/BrowserSettings";
import { GitSettings } from "@/settings/GitSettings";
import { NotificationsSettings } from "@/settings/NotificationsSettings";
import { OrchestrationSettings } from "@/settings/OrchestrationSettings";
import { copyConfigPath, openConfigFile } from "@/settings/settings-file";
import {
  SETTINGS_TARGETS,
  type SettingsRoute,
  type SettingsTarget,
} from "@/settings/settings-sections";
import { TerminalSettings } from "@/settings/TerminalSettings";
import { UpdatesSettings } from "@/settings/UpdatesSettings";
import { UsageSettings } from "@/settings/UsageSettings";
import { WorktreesSettings } from "@/settings/WorktreesSettings";
import { copy } from "@/ui-copy";
import { settingsPageCopy as text } from "@/ui-copy/settings-page";
import { useUpdateStore } from "@/updates/update-store";
import { useNavigationStore } from "@/navigation/navigation-store";
import { workbenchCopy as workbench } from "@/ui-copy/workbench";
import { useWorkbenchStore } from "@/workbench/workbench-store";

type TargetAction = (target: SettingsTarget) => void;

export function SettingsPanel({
  route,
  showTarget,
}: {
  route: SettingsRoute;
  showTarget: TargetAction;
}) {
  switch (route.section) {
    case "overview":
      return <Overview showTarget={showTarget} />;
    case "terminal":
      return (
        <TerminalSettings
          tab={route.tab === "behavior" ? "behavior" : "appearance"}
        />
      );
    case "projects":
      return route.tab === "git" ? (
        <Card>
          <GitSettings />
        </Card>
      ) : (
        <WorktreesSettings />
      );
    case "agents":
      return route.tab === "team" ? (
        <Card>
          <OrchestrationSettings />
        </Card>
      ) : route.tab === "limits" ? (
        <Card>
          <UsageSettings />
        </Card>
      ) : (
        <AgentsSettings />
      );
    case "bots":
      return (
        <Card>
          <BotsSettings />
        </Card>
      );
    case "browser":
      return route.tab === "engine" ? (
        <Card>
          <EngineSetting />
        </Card>
      ) : (
        <BrowserSettings />
      );
    case "system":
      return (
        <section className="grid gap-2">
          <h3 className="text-ui font-semibold">{text.notificationGroup}</h3>
          <Card>
            <NotificationsSettings />
          </Card>
        </section>
      );
    case "advanced":
      return <Advanced />;
    case "updates":
      return (
        <Card>
          <UpdatesSettings />
        </Card>
      );
  }
}

function Card({ children }: { children: React.ReactNode }) {
  return (
    <div className="grid min-w-0 gap-4 rounded-lg border border-hairline bg-sidebar p-3.5">
      {children}
    </div>
  );
}

function Advanced() {
  const path = useConfigStore((state) => state.snapshot?.path);
  return (
    <div className="grid gap-6">
      <section aria-labelledby="settings-config-file" className="grid gap-2">
        <h3
          id="settings-config-file"
          tabIndex={-1}
          className="text-ui font-semibold outline-none"
        >
          {copy.settings.file.label}
        </h3>
        <Card>
          <p className="text-nested text-muted-foreground">
            {text.configDescription}
          </p>
          <code
            data-selectable
            className="rounded-md border border-hairline bg-background px-2.5 py-2 text-nested break-all text-foreground"
          >
            {path}
          </code>
          <div className="flex flex-wrap gap-2">
            <Button
              variant="outline"
              size="sm"
              onClick={() => void openConfigFile()}
            >
              {copy.settings.file.open}
            </Button>
            <Button
              variant="ghost"
              size="sm"
              disabled={!path}
              onClick={() => path && void copyConfigPath(path)}
            >
              <CopyIcon aria-hidden />
              {text.copyPath}
            </Button>
          </div>
        </Card>
      </section>
      <section aria-labelledby="settings-lynx-next" className="grid gap-2">
        <h3 id="settings-lynx-next" className="text-ui font-semibold">
          {workbench.name}
        </h3>
        <Card>
          <p className="text-nested text-muted-foreground">
            {workbench.entryDescription}
          </p>
          <div>
            <Button
              variant="outline"
              size="sm"
              onClick={() => {
                useNavigationStore.getState().closeSettings();
                useWorkbenchStore.getState().show();
              }}
            >
              <SparkleIcon aria-hidden />
              {workbench.open}
            </Button>
          </div>
        </Card>
      </section>
    </div>
  );
}

function jumpTo(id: string, showTarget: TargetAction) {
  const target = SETTINGS_TARGETS.find((entry) => entry.id === id);
  if (target) showTarget(target);
}

function Overview({ showTarget }: { showTarget: TargetAction }) {
  const entries = useAgentCatalogStore((state) => state.entries);
  const update = useUpdateStore((state) => state.status?.phase);
  const agentIssues = (entries ?? []).filter(
    (entry) => entry.hooks.state === "partial" || entry.hooks.state === "error",
  );
  const hasUpdate = update?.kind === "available";
  return (
    <div className="grid min-w-0 items-start gap-6 min-[965px]:grid-cols-[minmax(0,1.15fr)_minmax(0,.85fr)]">
      <section aria-labelledby="settings-common" className="grid gap-2">
        <h3 id="settings-common" className="text-ui font-semibold">
          {text.common}
        </h3>
        <div className="grid divide-y divide-hairline rounded-lg border border-hairline bg-sidebar">
          <OverviewRow
            icon={TerminalIcon}
            label={text.sections.terminal.label}
            hint={text.sections.terminal.description}
            onClick={() => jumpTo("terminal-font-family", showTarget)}
          />
          <OverviewRow
            icon={FolderSimpleIcon}
            label={copy.settings.worktrees.directory.label}
            hint={copy.settings.worktrees.directory.hint}
            onClick={() => jumpTo("worktrees-directory", showTarget)}
          />
          <OverviewRow
            icon={LockIcon}
            label={text.tabs.permissions}
            hint={text.sections.browser.description}
            onClick={() => jumpTo("browser-agent-access", showTarget)}
          />
        </div>
      </section>
      <section aria-labelledby="settings-attention" className="grid gap-2">
        <h3 id="settings-attention" className="text-ui font-semibold">
          {text.attention}
        </h3>
        <div className="grid divide-y divide-hairline rounded-lg border border-hairline bg-sidebar">
          {hasUpdate && (
            <OverviewRow
              icon={ArrowsClockwiseIcon}
              label={copy.settings.updates.available(update.version)}
              hint={copy.settings.updates.title}
              onClick={() => jumpTo("updates-automatic", showTarget)}
            />
          )}
          {agentIssues.map((entry) => (
            <OverviewRow
              key={entry.harness}
              icon={SparkleIcon}
              label={copy.settings.agents.harnesses[entry.harness].name}
              hint={
                entry.hooks.state === "partial"
                  ? copy.settings.agents.hooks.states.partial
                  : copy.settings.agents.hooks.states.error
              }
              onClick={() => jumpTo(`agent-${entry.harness}`, showTarget)}
            />
          ))}
          {!hasUpdate && agentIssues.length === 0 && (
            <p className="px-3.5 py-3 text-nested text-muted-foreground">
              {text.ready}
            </p>
          )}
        </div>
      </section>
    </div>
  );
}

function OverviewRow({
  icon: Icon,
  label,
  hint,
  onClick,
}: {
  icon: IconComponent;
  label: string;
  hint: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex min-w-0 items-center gap-2.5 rounded-md px-3.5 py-3 text-left hover:bg-sidebar-accent/60 focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-ring focus-visible:outline-none"
    >
      <Icon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
      <span className="min-w-0 flex-1">
        <span className="block font-medium">{label}</span>
        <span className="mt-0.5 block text-nested text-muted-foreground">
          {hint}
        </span>
      </span>
      <CaretRightIcon
        aria-hidden
        className="size-3 shrink-0 text-muted-foreground"
      />
    </button>
  );
}
