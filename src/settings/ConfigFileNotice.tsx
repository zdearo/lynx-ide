import { WarningIcon } from "@phosphor-icons/react";

import { Button } from "@/components/ui/button";
import { openConfigFile } from "@/settings/settings-file";
import { useConfigStore } from "@/config/config-store";
import { copy } from "@/ui-copy";

/** Says what is wrong with the config file, if anything, without ever hiding the rest of the screen. */
export function ConfigFileNotice() {
  const snapshot = useConfigStore((state) => state.snapshot);
  if (!snapshot || (!snapshot.fileBroken && snapshot.issues.length === 0)) {
    return null;
  }

  return (
    <div
      role="alert"
      className="flex gap-2 rounded-lg bg-destructive/10 p-3 text-xs text-destructive"
    >
      <WarningIcon className="mt-0.5 size-3.5 shrink-0" aria-hidden />
      <div className="min-w-0 flex-1 space-y-1">
        <p className="font-medium">
          {snapshot.fileBroken
            ? copy.settings.file.brokenTitle
            : copy.settings.file.issuesTitle}
        </p>
        {snapshot.fileBroken && <p>{copy.settings.file.brokenBody}</p>}
        <ul className="grid gap-0.5" data-selectable>
          {snapshot.issues.map((issue) => (
            <li key={`${issue.key}-${issue.message}`}>
              {issue.key ? <code>{issue.key}</code> : null}
              {issue.key ? ": " : ""}
              {issue.message}
              {!snapshot.fileBroken && ` (${copy.settings.file.usingDefault})`}
            </li>
          ))}
        </ul>
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <span className="min-w-0 text-muted-foreground">
            {copy.settings.file.label}:{" "}
            <code data-selectable className="break-all">
              {snapshot.path}
            </code>
          </span>
          <Button
            size="xs"
            variant="outline"
            onClick={() => void openConfigFile()}
          >
            {copy.settings.file.open}
          </Button>
        </div>
      </div>
    </div>
  );
}
