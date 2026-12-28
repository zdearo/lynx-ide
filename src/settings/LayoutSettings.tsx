import type { ChoiceOption } from "@/settings/choice-field";
import { ChoiceSetting } from "@/settings/SettingFields";
import { useSettings } from "@/settings/use-settings";
import { copy } from "@/ui-copy";

const MODE_OPTIONS: ChoiceOption[] = [
  { value: "canvas", label: copy.settings.layout.canvas },
  { value: "chat", label: copy.settings.layout.chat },
];

export function LayoutSettings() {
  const { config, disabled, save } = useSettings();
  if (!config) return null;

  return (
    <ChoiceSetting
      id="layout-mode"
      label={copy.settings.layout.label}
      hint={copy.settings.layout.hint}
      value={config.layout.mode}
      defaultValue="canvas"
      options={MODE_OPTIONS}
      disabled={disabled}
      onCommit={(mode) =>
        save({
          ...config,
          layout: { mode: mode === "chat" ? "chat" : "canvas" },
        })
      }
    />
  );
}
