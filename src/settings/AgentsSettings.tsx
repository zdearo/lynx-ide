import { useEffect, useState, type ReactNode } from "react";
import { toast } from "sonner";

import { useAgentCatalogStore } from "@/agents/agent-catalog-store";
import {
  commands,
  type AgentEntry,
  type AppConfig,
  type HarnessId,
} from "@/bindings";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { ArrowsClockwiseIcon } from "@phosphor-icons/react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import {
  ChoiceSetting,
  SwitchSetting,
  TextSetting,
} from "@/settings/SettingFields";
import { updateSettings } from "@/settings/update-settings";
import { useSettings } from "@/settings/use-settings";
import { SettingsFieldGroup } from "@/settings/SettingsFieldGroup";
import {
  withLaunchArgument,
  withLaunchMode,
  yoloFlag,
} from "@/agents/agent-presets";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/** The agents found on this computer get a switch; the rest are listed for information only. */
export function AgentsSettings() {
  const entries = useAgentCatalogStore((state) => state.entries);
  const { config, disabled } = useSettings();
  const [installReview, setInstallReview] = useState<AgentEntry | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [refreshError, setRefreshError] = useState<string | null>(null);
  const [yoloPending, setYoloPending] = useState(false);
  const [busy, setBusy] = useState(false);
  const text = copy.settings.agents;

  const load = useAgentCatalogStore((state) => state.load);
  useEffect(() => {
    let current = true;
    void load().catch((error: unknown) => {
      if (current) setRefreshError(errorMessage(error));
    });
    return () => {
      current = false;
    };
  }, [load]);

  async function refreshCatalog() {
    setRefreshing(true);
    setRefreshError(null);
    try {
      await load();
    } catch (error) {
      setRefreshError(errorMessage(error));
    } finally {
      setRefreshing(false);
    }
  }

  async function updateMode(mode: AppConfig["agents"]["launchMode"]) {
    await updateSettings((latest) => withLaunchMode(latest, mode));
  }

  const onThisComputer = (entries ?? []).filter(
    (entry) => entry.found || entry.hooks.state !== "notInstalled",
  );
  const elsewhere = (entries ?? []).filter(
    (entry) => !(entry.found || entry.hooks.state !== "notInstalled"),
  );

  /** The switch is the yes: the agent's settings change as soon as it is flipped. */
  async function setOn(entry: AgentEntry, turnOn: boolean) {
    setInstallReview(null);
    setBusy(true);
    try {
      const status = await unwrap(
        turnOn
          ? commands.installHooks(entry.harness)
          : commands.removeHooks(entry.harness),
      );
      // The agent is on once its hooks are in; the browser tools are a part that can fail alone.
      if (status.detail) {
        toast.warning(text.partlyDone, {
          description: status.detail,
          toasterId: "settings",
        });
      }
      await refreshCatalog();
    } catch (error) {
      toast.error(text.failed, {
        description: errorMessage(error),
        toasterId: "settings",
      });
    } finally {
      setBusy(false);
    }
  }

  async function confirmYolo() {
    if (!config) return;
    setBusy(true);
    try {
      await updateMode("yolo");
      setYoloPending(false);
    } catch (error) {
      toast.error(text.failed, {
        description: errorMessage(error),
        toasterId: "settings",
      });
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="grid gap-5">
      <Section
        id="agents-detected"
        title={text.detected}
        action={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={refreshing || busy}
            onClick={() => void refreshCatalog()}
          >
            <ArrowsClockwiseIcon
              aria-hidden
              className={cn(refreshing && "motion-safe:animate-spin")}
            />
            {refreshing ? text.checking : text.refresh}
          </Button>
        }
      >
        {refreshError && (
          <li role="alert" className="px-3.5 py-3 text-nested text-destructive">
            {text.catalogFailed}: {refreshError}
          </li>
        )}
        {entries === null && !refreshError && (
          <li
            role="status"
            className="px-3.5 py-3 text-nested text-muted-foreground"
          >
            {text.checking}
          </li>
        )}
        {entries !== null && onThisComputer.length === 0 && !refreshError && (
          <li className="px-3.5 py-3 text-nested text-muted-foreground">
            {text.noneDetected}
          </li>
        )}
        {onThisComputer.map((entry) => {
          const name = text.harnesses[entry.harness].name;
          const partial = entry.hooks.state === "partial";
          const unreadable = entry.hooks.state === "error";
          const installed = entry.hooks.state === "installed";
          return (
            <li
              key={entry.harness}
              id={`agent-${entry.harness}`}
              className="grid gap-3 px-3.5 py-3"
            >
              <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
                <AgentIcon harness={entry.harness} />
                <div className="min-w-24 flex-1">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span className="text-ui font-medium">{name}</span>
                    <AgentState entry={entry} />
                  </div>
                  <p className="mt-0.5 text-nested wrap-anywhere text-muted-foreground">
                    {entry.hooks.detail ??
                      (unreadable
                        ? text.hooks.hints.error
                        : !entry.found
                          ? text.hooks.hints.missing
                          : partial
                            ? text.hooks.hints.partial
                            : installed
                              ? text.hooks.hints.active
                              : text.hooks.hints.detected)}
                  </p>
                </div>
                {partial && entry.found ? (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={busy || refreshing}
                    aria-label={text.reviewFor(name)}
                    onClick={() => setInstallReview(entry)}
                  >
                    {text.review}
                  </Button>
                ) : (
                  <Switch
                    id={`agent-${entry.harness}-switch`}
                    aria-label={text.use(name)}
                    checked={installed}
                    disabled={
                      busy ||
                      refreshing ||
                      unreadable ||
                      (!entry.found && !installed)
                    }
                    onCheckedChange={(turnOn) => void setOn(entry, turnOn)}
                  />
                )}
              </div>
              {config && installed && (
                <ArgumentsField
                  harness={entry.harness}
                  config={config}
                  disabled={disabled}
                />
              )}
            </li>
          );
        })}
      </Section>

      {elsewhere.length > 0 && (
        <Section id="agents-elsewhere" title={text.undetected}>
          {elsewhere.map((entry) => (
            <li
              key={entry.harness}
              id={`agent-${entry.harness}`}
              className="flex items-center gap-3 px-3.5 py-3"
            >
              <AgentIcon harness={entry.harness} muted />
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span className="text-ui font-medium">
                    {text.harnesses[entry.harness].name}
                  </span>
                  <AgentState entry={entry} />
                </div>
                <p className="mt-0.5 text-nested text-muted-foreground">
                  {text.hooks.hints.missing}
                </p>
              </div>
            </li>
          ))}
        </Section>
      )}

      {config && (
        <SettingsFieldGroup title={text.launchMode.group}>
          <ChoiceSetting
            inline
            id="agents-launch-mode"
            label={text.launchMode.label}
            hint={text.launchMode.hint}
            value={config.agents.launchMode}
            defaultValue="manual"
            options={[
              { value: "manual", label: text.launchMode.manual },
              { value: "yolo", label: text.launchMode.yolo },
            ]}
            disabled={disabled || busy}
            onCommit={async (mode) => {
              // YOLO skips permission prompts; the existing confirmation still applies.
              if (mode === "yolo") setYoloPending(true);
              else await updateMode("manual");
            }}
          />
        </SettingsFieldGroup>
      )}

      <AlertDialog
        open={installReview !== null}
        onOpenChange={(open) => {
          if (!open) setInstallReview(null);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {installReview &&
                text.reviewFor(text.harnesses[installReview.harness].name)}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {text.hooks.repairHint}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{text.launchMode.cancel}</AlertDialogCancel>
            <AlertDialogAction
              onClick={() => {
                if (installReview) void setOn(installReview, true);
              }}
            >
              {text.hooks.repair}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      <AlertDialog
        open={yoloPending}
        onOpenChange={(open) => {
          if (!open && !busy) setYoloPending(false);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{text.launchMode.confirmTitle}</AlertDialogTitle>
            <AlertDialogDescription>
              {text.launchMode.confirmBody}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={busy}>
              {text.launchMode.cancel}
            </AlertDialogCancel>
            <AlertDialogAction
              disabled={busy}
              onClick={(event) => {
                // Stay open until the change lands, so a failure can be read here.
                event.preventDefault();
                void confirmYolo();
              }}
            >
              {text.launchMode.confirm}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}

/**
 * The launch arguments of an agent that is on: a switch, and the text box while the switch is on.
 * Turning the switch off drops the text. Under YOLO the hint names the flag the agent starts with.
 */
function ArgumentsField({
  harness,
  config,
  disabled,
}: {
  harness: HarnessId;
  config: AppConfig;
  disabled: boolean;
}) {
  const text = copy.settings.agents;
  const name = text.harnesses[harness].name;
  const current = config.agents.launchArguments[harness];
  const enabled = current !== undefined;
  const presets = useAgentCatalogStore((state) => state.presets);
  const flag = yoloFlag(presets, harness);
  const yolo = config.agents.launchMode === "yolo";
  const hint = [
    text.launchArguments.hint,
    yolo
      ? flag
        ? text.launchArguments.yoloFlag(flag)
        : text.launchArguments.noYoloFlag
      : null,
  ]
    .filter((part): part is string => part !== null)
    .join(" ");

  return (
    <div className="grid gap-3 pl-10">
      <SwitchSetting
        id={`agent-arguments-on-${harness}`}
        label={text.launchArguments.toggle(name)}
        hint={hint}
        checked={enabled}
        disabled={disabled}
        onCommit={(on) =>
          updateSettings((latest) =>
            withLaunchArgument(latest, harness, on ? "" : null),
          )
        }
      />
      {enabled && (
        <TextSetting
          id={`agent-arguments-${harness}`}
          label={text.launchArguments.text(name)}
          hint={text.launchArguments.hint}
          placeholder={text.launchArguments.placeholder}
          value={current || null}
          disabled={disabled}
          onCommit={(next) =>
            updateSettings((latest) =>
              withLaunchArgument(latest, harness, next ?? ""),
            )
          }
        />
      )}
    </div>
  );
}

function Section({
  id,
  title,
  children,
  action,
}: {
  id: string;
  title: string;
  children: ReactNode;
  action?: ReactNode;
}) {
  return (
    <section aria-labelledby={id} className="grid min-w-0 gap-2">
      <div className="flex items-center justify-between gap-2">
        <h3 id={id} className="text-ui font-semibold">
          {title}
        </h3>
        {action}
      </div>
      <ul className="divide-y divide-hairline rounded-lg border border-hairline bg-sidebar">
        {children}
      </ul>
    </section>
  );
}

function AgentState({ entry }: { entry: AgentEntry }) {
  const text = copy.settings.agents;
  const state = entry.hooks.state;
  const label =
    state === "error"
      ? text.hooks.states.error
      : !entry.found
        ? text.notFound
        : state === "installed"
          ? text.hooks.states.active
          : state === "partial"
            ? text.hooks.states.partial
            : text.hooks.states.detected;
  const tone = !entry.found
    ? "text-muted-foreground"
    : state === "installed"
      ? "border-live/25 bg-live/8 text-live"
      : state === "error"
        ? "border-destructive/25 bg-destructive/8 text-destructive"
        : state === "partial"
          ? "border-attention/25 bg-attention/8 text-attention"
          : "text-muted-foreground";
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1.5 rounded-sm border border-hairline px-1.5 py-0.5 text-meta",
        tone,
      )}
    >
      <span aria-hidden className="size-1.5 rounded-full bg-current" />
      {label}
    </span>
  );
}

function AgentIcon({
  harness,
  muted = false,
}: {
  harness: HarnessId;
  muted?: boolean;
}) {
  return (
    <span
      className={
        muted
          ? "flex size-7 shrink-0 items-center justify-center rounded-md border border-border/50 bg-background/50 opacity-60"
          : "flex size-7 shrink-0 items-center justify-center rounded-md border border-border/50 bg-background/50"
      }
    >
      <AgentBrandIcon harness={harness} className="size-4 text-agent" />
    </span>
  );
}
