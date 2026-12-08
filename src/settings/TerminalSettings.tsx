import type { AppConfig, ColorScheme } from "@/bindings";
import { CaretRightIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { friendlyConfigError } from "@/config/config-store";
import { errorMessage } from "@/lib/error-message";
import { isMacPlatform } from "@/platform-shortcuts";
import type { ChoiceOption } from "@/settings/choice-field";
import {
  ChoiceSetting,
  StepperSetting,
  SwitchSetting,
} from "@/settings/SettingFields";
import { SettingsFieldGroup } from "@/settings/SettingsFieldGroup";
import { TerminalSettingsPreview } from "@/settings/TerminalSettingsPreview";
import { updateSettings } from "@/settings/update-settings";
import { useInstalledShells } from "@/settings/use-installed-shells";
import { useSettings } from "@/settings/use-settings";
import { isColourScheme } from "@/terminal/terminal-color-schemes";
import { copy } from "@/ui-copy";

const MIN_FONT_SIZE = 8;
const MAX_FONT_SIZE = 32;

// Common monospace families per platform. A family not installed here falls back to the bundled font.
const FONT_PRESETS: ChoiceOption[] = [
  { value: null, label: copy.settings.terminal.fontFamily.bundled },
  {
    value: "SF Mono, Menlo, monospace",
    label: copy.settings.terminal.fontFamily.sfMono,
  },
  {
    value: "Cascadia Mono, Consolas, monospace",
    label: copy.settings.terminal.fontFamily.cascadia,
  },
  {
    value: "Fira Code, monospace",
    label: copy.settings.terminal.fontFamily.fira,
  },
];

const numbers = new Intl.NumberFormat();
const SCROLLBACK_OPTIONS: ChoiceOption[] = [
  1_000, 5_000, 10_000, 50_000, 100_000,
].map((lines) => ({ value: String(lines), label: numbers.format(lines) }));

const BELL_OPTIONS: ChoiceOption[] = [
  { value: "none", label: copy.settings.terminal.bell.none },
  { value: "visual", label: copy.settings.terminal.bell.visual },
];

// Every theme's name comes from the copy, typed so a theme cannot be left out of it.
const THEME_NAMES: Record<ColorScheme, string> = copy.settings.terminal.themes;
const THEMES: ChoiceOption[] = Object.entries(THEME_NAMES).map(
  ([value, label]) => ({ value, label }),
);

type TerminalPatch = Partial<AppConfig["terminal"]>;

export function TerminalSettings({ tab }: { tab: "appearance" | "behavior" }) {
  const { config, defaults, disabled } = useSettings();
  const shells = useInstalledShells();
  if (!config || !defaults) return null;
  const text = copy.settings.terminal;
  const terminal = config.terminal;
  const defaultTerminal = defaults.terminal;

  async function update(patch: TerminalPatch) {
    const keys = Object.keys(patch) as (keyof TerminalPatch)[];
    let previous: TerminalPatch = {};
    await updateSettings((latest) => {
      previous = Object.fromEntries(
        keys.map((key) => [key, latest.terminal[key]]),
      );
      return { ...latest, terminal: { ...latest.terminal, ...patch } };
    });

    toast.success(text.saved, {
      id: "terminal-settings-change",
      toasterId: "settings",
      action: {
        label: text.undo,
        onClick: () => {
          let undone = false;
          void updateSettings((latest) => {
            if (!keys.every((key) => latest.terminal[key] === patch[key]))
              return latest;
            undone = true;
            return { ...latest, terminal: { ...latest.terminal, ...previous } };
          }).then(
            () =>
              undone
                ? toast.success(text.undone, { toasterId: "settings" })
                : toast.info(text.undoUnavailable, { toasterId: "settings" }),
            (error: unknown) =>
              toast.error(friendlyConfigError(errorMessage(error)), {
                toasterId: "settings",
              }),
          );
        },
      },
    });
  }

  const shellOptions: ChoiceOption[] = [
    { value: null, label: text.shell.login },
    ...shells.map((path) => ({ value: path, label: path })),
  ];

  if (tab === "appearance") {
    return (
      <div className="@container/appearance">
        <div className="grid items-start gap-6 @min-3xl/appearance:grid-cols-[minmax(0,1.15fr)_minmax(0,0.85fr)]">
          <div className="grid min-w-0 gap-5">
            <SettingsFieldGroup title={text.groups.text}>
              <ChoiceSetting
                inline
                id="terminal-font-family"
                label={copy.settings.terminal.fontFamily.label}
                hint={copy.settings.terminal.fontFamily.hint}
                value={terminal.fontFamily}
                defaultValue={defaultTerminal.fontFamily}
                options={FONT_PRESETS}
                custom={{
                  label: copy.settings.terminal.fontFamily.custom,
                  placeholder: copy.settings.terminal.fontFamily.placeholder,
                }}
                disabled={disabled}
                onCommit={(fontFamily) => update({ fontFamily })}
              />
              <StepperSetting
                inline
                id="terminal-font-size"
                label={copy.settings.terminal.fontSize.label}
                hint={copy.settings.terminal.fontSize.hint}
                value={terminal.fontSize}
                defaultValue={defaultTerminal.fontSize}
                min={MIN_FONT_SIZE}
                max={MAX_FONT_SIZE}
                disabled={disabled}
                onCommit={(fontSize) => update({ fontSize })}
              />
            </SettingsFieldGroup>
            <SettingsFieldGroup title={text.groups.colors}>
              <ChoiceSetting
                inline
                id="terminal-color-scheme"
                label={copy.settings.terminal.colorScheme.label}
                hint={copy.settings.terminal.colorScheme.hint}
                value={terminal.colorScheme}
                defaultValue={defaultTerminal.colorScheme}
                options={THEMES}
                disabled={disabled}
                onCommit={async (value) => {
                  if (value !== null && isColourScheme(value)) {
                    await update({ colorScheme: value });
                  }
                }}
              />
              <ChoiceSetting
                inline
                id="terminal-text-colours"
                label={copy.settings.terminal.textColours.label}
                hint={copy.settings.terminal.textColours.hint}
                value={terminal.textColorScheme}
                defaultValue={defaultTerminal.textColorScheme}
                options={[
                  {
                    value: null,
                    label: copy.settings.terminal.textColours.sameAsTheme,
                  },
                  ...THEMES,
                ]}
                disabled={disabled}
                onCommit={(value) =>
                  update({
                    textColorScheme:
                      value !== null && isColourScheme(value) ? value : null,
                  })
                }
              />
            </SettingsFieldGroup>
            <details className="group/reset rounded-lg border border-hairline bg-sidebar">
              <summary className="flex cursor-pointer list-none items-center gap-2 px-3.5 py-3 text-ui font-medium focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring [&::-webkit-details-marker]:hidden">
                <CaretRightIcon
                  aria-hidden
                  className="size-3.5 shrink-0 text-muted-foreground group-open/reset:rotate-90"
                />
                {text.restore.title}
              </summary>
              <div className="grid justify-items-start gap-2 px-3.5 pb-3">
                <p className="text-nested text-muted-foreground">
                  {text.restore.hint}
                </p>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={
                    disabled ||
                    (terminal.fontFamily === defaultTerminal.fontFamily &&
                      terminal.fontSize === defaultTerminal.fontSize &&
                      terminal.colorScheme === defaultTerminal.colorScheme &&
                      terminal.textColorScheme ===
                        defaultTerminal.textColorScheme)
                  }
                  onClick={() => {
                    void update({
                      fontFamily: defaultTerminal.fontFamily,
                      fontSize: defaultTerminal.fontSize,
                      colorScheme: defaultTerminal.colorScheme,
                      textColorScheme: defaultTerminal.textColorScheme,
                    }).catch((error: unknown) =>
                      toast.error(friendlyConfigError(errorMessage(error)), {
                        toasterId: "settings",
                      }),
                    );
                  }}
                >
                  {text.restore.action}
                </Button>
              </div>
            </details>
          </div>
          <TerminalSettingsPreview terminal={terminal} />
        </div>
      </div>
    );
  }

  return (
    <div className="grid gap-5">
      <SettingsFieldGroup title={text.groups.newTerminals}>
        <ChoiceSetting
          inline
          id="terminal-shell"
          label={copy.settings.terminal.shell.label}
          hint={copy.settings.terminal.shell.hint}
          value={terminal.shell}
          defaultValue={defaultTerminal.shell}
          options={shellOptions}
          custom={{
            label: copy.settings.terminal.shell.custom,
            placeholder: copy.settings.terminal.shell.placeholder,
          }}
          disabled={disabled}
          onCommit={(shell) => update({ shell })}
        />
        <ChoiceSetting
          inline
          id="terminal-scrollback"
          label={copy.settings.terminal.scrollback.label}
          hint={copy.settings.terminal.scrollback.hint}
          value={String(terminal.scrollback)}
          defaultValue={String(defaultTerminal.scrollback)}
          options={SCROLLBACK_OPTIONS}
          disabled={disabled}
          onCommit={async (lines) => {
            if (lines) await update({ scrollback: Number(lines) });
          }}
        />
        <SwitchSetting
          id="terminal-pty-daemon"
          label={copy.settings.terminal.ptyDaemon.label}
          hint={copy.settings.terminal.ptyDaemon.hint}
          checked={terminal.ptyDaemon}
          disabled={disabled}
          onCommit={(ptyDaemon) => update({ ptyDaemon })}
        />
      </SettingsFieldGroup>
      <SettingsFieldGroup title={text.groups.interaction}>
        <SwitchSetting
          id="terminal-copy-on-select"
          label={copy.settings.terminal.copyOnSelect.label}
          hint={copy.settings.terminal.copyOnSelect.hint}
          checked={terminal.copyOnSelect}
          disabled={disabled}
          onCommit={(copyOnSelect) => update({ copyOnSelect })}
        />
        <ChoiceSetting
          inline
          id="terminal-bell"
          label={copy.settings.terminal.bell.label}
          hint={copy.settings.terminal.bell.hint}
          value={terminal.bell}
          defaultValue={defaultTerminal.bell}
          options={BELL_OPTIONS}
          disabled={disabled}
          onCommit={(bell) =>
            update({ bell: bell === "none" ? "none" : "visual" })
          }
        />
        {isMacPlatform() && (
          <SwitchSetting
            id="terminal-option-as-meta"
            label={copy.settings.terminal.optionAsMeta.label}
            hint={copy.settings.terminal.optionAsMeta.hint}
            checked={terminal.macOptionIsMeta}
            disabled={disabled}
            onCommit={(macOptionIsMeta) => update({ macOptionIsMeta })}
          />
        )}
        <SwitchSetting
          id="terminal-close-on-exit"
          label={copy.settings.terminal.closeOnExit.label}
          hint={copy.settings.terminal.closeOnExit.hint}
          checked={terminal.closeOnExit}
          disabled={disabled}
          onCommit={(closeOnExit) => update({ closeOnExit })}
        />
        <SwitchSetting
          id="terminal-confirm-close"
          label={copy.settings.terminal.confirmClose.label}
          hint={copy.settings.terminal.confirmClose.hint}
          checked={terminal.confirmClose}
          disabled={disabled}
          onCommit={(confirmClose) => update({ confirmClose })}
        />
      </SettingsFieldGroup>
    </div>
  );
}
