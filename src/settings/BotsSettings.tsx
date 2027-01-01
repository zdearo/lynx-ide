import { useBotsStore } from "@/bots/bots-store";
import { JevSettings } from "@/settings/JevSettings";
import { SwitchSetting } from "@/settings/SettingFields";
import { useSettings } from "@/settings/use-settings";
import { copy } from "@/ui-copy";

export function BotsSettings() {
  const { config, disabled, save } = useSettings();
  if (!config) return null;
  const text = copy.settings.bots;

  return (
    <>
      <p className="text-nested text-muted-foreground">{text.intro}</p>
      <SwitchSetting
        id="bots-lynx-enabled"
        label={text.lynx.label}
        hint={text.lynx.hint}
        checked={config.bots.lynx.enabled}
        disabled={disabled}
        onCommit={async (enabled) => {
          await save({
            ...config,
            bots: { ...config.bots, lynx: { enabled } },
          });
          await useBotsStore.getState().load();
        }}
      />
      <SwitchSetting
        id="bots-memory-capture"
        label={text.memory.label}
        hint={text.memory.hint}
        checked={config.bots.memory.capture}
        disabled={disabled}
        onCommit={(capture) =>
          save({
            ...config,
            bots: { ...config.bots, memory: { capture } },
          })
        }
      />

      <JevSettings />
    </>
  );
}
