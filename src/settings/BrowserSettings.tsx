import { useEffect, useState } from "react";
import { toast } from "sonner";

import type { AgentBrowserAccess } from "@/bindings";
import { EngineProgressBar } from "@/browser/EngineProgressBar";
import { useBrowserStore } from "@/browser/browser-store";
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
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { errorMessage } from "@/lib/error-message";
import { SettingsFieldGroup } from "@/settings/SettingsFieldGroup";
import type { ChoiceOption } from "@/settings/choice-field";
import { ChoiceSetting, TextAreaSetting } from "@/settings/SettingFields";
import { updateSettings } from "@/settings/update-settings";
import { useSettings } from "@/settings/use-settings";
import { copy } from "@/ui-copy";
import { settingsPageCopy } from "@/ui-copy/settings-page";

const ACCESS_OPTIONS: ChoiceOption[] = [
  { value: "full", label: copy.settings.browser.access.full },
  { value: "readOnly", label: copy.settings.browser.access.readOnly },
  { value: "off", label: copy.settings.browser.access.off },
];

const EXTRA_PERMISSIONS = [
  {
    key: "agentEvaluate",
    id: "browser-agent-evaluate",
    text: copy.settings.browser.extras.evaluate,
  },
  {
    key: "agentUpload",
    id: "browser-agent-upload",
    text: copy.settings.browser.extras.upload,
  },
  {
    key: "agentDownload",
    id: "browser-agent-download",
    text: copy.settings.browser.extras.download,
  },
] as const;

type ExtraPermissionKey = (typeof EXTRA_PERMISSIONS)[number]["key"];

function isAccess(value: string | null): value is AgentBrowserAccess {
  return value === "full" || value === "readOnly" || value === "off";
}

/** What engine is installed, and the buttons to download, update or remove it. */
export function EngineSetting() {
  const engine = useBrowserStore((s) => s.engine);
  const busy = useBrowserStore((s) => s.engineBusy);
  const error = useBrowserStore((s) => s.engineError);
  const load = useBrowserStore((s) => s.loadEngine);
  const install = useBrowserStore((s) => s.installEngine);
  const remove = useBrowserStore((s) => s.removeEngine);
  const text = copy.settings.browser.engine;

  useEffect(() => {
    void load();
  }, [load]);

  if (!engine) return null;
  const status =
    engine.state === "missing"
      ? text.missing
      : engine.state === "outdated"
        ? text.outdated
        : text.ready(engine.version);

  return (
    <div className="grid gap-1.5">
      <Label id="browser-engine-label">{text.label}</Label>
      <div
        role="group"
        aria-labelledby="browser-engine-label"
        className="flex items-center justify-between gap-3"
      >
        <span className="min-w-0 text-sm" role="status">
          {status}
        </span>
        <div className="flex shrink-0 gap-2">
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={() => void install(engine.state !== "missing")}
          >
            {engine.state === "missing"
              ? text.install
              : engine.state === "outdated"
                ? text.update
                : text.reinstall}
          </Button>
          {engine.state !== "missing" && (
            <Button
              size="sm"
              variant="ghost"
              disabled={busy}
              onClick={() => void remove()}
            >
              {text.remove}
            </Button>
          )}
        </div>
      </div>
      {busy && <EngineProgressBar />}
      {error ? (
        <p role="alert" className="text-nested text-destructive">
          {error}
        </p>
      ) : (
        <p className="text-nested text-muted-foreground">{text.hint}</p>
      )}
    </div>
  );
}

export function BrowserSettings() {
  const { config, disabled } = useSettings();
  const [approveFull, setApproveFull] = useState(false);
  const [accessBusy, setAccessBusy] = useState(false);
  const [pendingPermission, setPendingPermission] =
    useState<ExtraPermissionKey | null>(null);
  const [permissionBusy, setPermissionBusy] = useState(false);
  if (!config) return null;
  const browser = config.browser;

  const text = settingsPageCopy.browser;
  const extras = copy.settings.browser.extras;
  const pending =
    EXTRA_PERMISSIONS.find(
      (permission) => permission.key === pendingPermission,
    ) ?? null;

  async function saveAccess(access: AgentBrowserAccess) {
    await updateSettings((latest) => ({
      ...latest,
      browser: { ...latest.browser, agentAccess: access },
    }));
  }

  async function savePermission(key: ExtraPermissionKey, value: boolean) {
    await updateSettings((latest) => ({
      ...latest,
      browser: { ...latest.browser, [key]: value },
    }));
  }

  async function togglePermission(key: ExtraPermissionKey, next: boolean) {
    if (next) {
      setPendingPermission(key);
      return;
    }
    try {
      await savePermission(key, false);
    } catch (failure) {
      toast.error(text.fullFailed, {
        description: errorMessage(failure),
        toasterId: "settings",
      });
    }
  }

  async function confirmPermission() {
    if (pendingPermission === null) return;
    setPermissionBusy(true);
    try {
      await savePermission(pendingPermission, true);
      setPendingPermission(null);
    } catch (failure) {
      toast.error(text.fullFailed, {
        description: errorMessage(failure),
        toasterId: "settings",
      });
    } finally {
      setPermissionBusy(false);
    }
  }

  async function approveAccess() {
    setAccessBusy(true);
    try {
      await saveAccess("full");
      setApproveFull(false);
    } catch (failure) {
      toast.error(text.fullFailed, {
        description: errorMessage(failure),
        toasterId: "settings",
      });
    } finally {
      setAccessBusy(false);
    }
  }

  return (
    <>
      <SettingsFieldGroup title={text.accessGroup}>
        <ChoiceSetting
          inline
          id="browser-agent-access"
          label={copy.settings.browser.access.label}
          hint={copy.settings.browser.access.hint}
          value={browser.agentAccess}
          defaultValue="full"
          options={ACCESS_OPTIONS}
          disabled={disabled || accessBusy}
          onCommit={async (access) => {
            if (!isAccess(access) || access === browser.agentAccess) return;
            if (access === "full") setApproveFull(true);
            else await saveAccess(access);
          }}
        />
        <TextAreaSetting
          id="browser-allowed-sites"
          label={copy.settings.browser.sites.label}
          hint={copy.settings.browser.sites.hint}
          placeholder={copy.settings.browser.sites.placeholder}
          value={
            browser.allowedSites.length > 0
              ? browser.allowedSites.join("\n")
              : null
          }
          disabled={disabled}
          onCommit={(text) =>
            updateSettings((latest) => ({
              ...latest,
              browser: {
                ...latest.browser,
                allowedSites: (text ?? "")
                  .split("\n")
                  .map((site) => site.trim())
                  .filter((site) => site !== ""),
              },
            }))
          }
        />
      </SettingsFieldGroup>
      <SettingsFieldGroup title={extras.group}>
        <p className="text-nested text-muted-foreground">{extras.intro}</p>
        {EXTRA_PERMISSIONS.map((permission) => (
          <div key={permission.key} className="grid gap-1.5">
            <div className="flex items-start justify-between gap-4">
              <div className="grid gap-0.5">
                <Label htmlFor={permission.id}>{permission.text.label}</Label>
                <p
                  id={`${permission.id}-note`}
                  className="text-nested text-muted-foreground"
                >
                  {permission.text.hint}
                </p>
              </div>
              <Switch
                id={permission.id}
                checked={browser[permission.key]}
                disabled={disabled || permissionBusy}
                aria-describedby={`${permission.id}-note`}
                onCheckedChange={(next) =>
                  void togglePermission(permission.key, next)
                }
              />
            </div>
          </div>
        ))}
      </SettingsFieldGroup>
      {pending !== null && (
        <AlertDialog
          open
          onOpenChange={(open) => {
            if (!open && !permissionBusy) setPendingPermission(null);
          }}
        >
          <AlertDialogContent
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              document.getElementById(pending.id)?.focus();
            }}
          >
            <AlertDialogHeader>
              <AlertDialogTitle>{pending.text.riskTitle}</AlertDialogTitle>
              <AlertDialogDescription>
                {pending.text.riskDescription}
              </AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>
              <AlertDialogCancel disabled={permissionBusy}>
                {text.fullCancel}
              </AlertDialogCancel>
              <AlertDialogAction
                disabled={disabled || permissionBusy}
                onClick={(event) => {
                  event.preventDefault();
                  void confirmPermission();
                }}
              >
                {pending.text.riskConfirm}
              </AlertDialogAction>
            </AlertDialogFooter>
          </AlertDialogContent>
        </AlertDialog>
      )}
      <AlertDialog
        open={approveFull}
        onOpenChange={(open) => {
          if (!open && !accessBusy) setApproveFull(false);
        }}
      >
        <AlertDialogContent
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            document.getElementById("browser-agent-access")?.focus();
          }}
        >
          <AlertDialogHeader>
            <AlertDialogTitle>{text.fullTitle}</AlertDialogTitle>
            <AlertDialogDescription>
              {text.fullDescription}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={accessBusy}>
              {text.fullCancel}
            </AlertDialogCancel>
            <AlertDialogAction
              disabled={disabled || accessBusy}
              onClick={(event) => {
                event.preventDefault();
                void approveAccess();
              }}
            >
              {text.fullConfirm}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
