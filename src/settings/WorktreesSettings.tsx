import { useEffect, useState } from "react";
import { homeDir } from "@tauri-apps/api/path";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderSimpleIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { friendlyConfigError } from "@/config/config-store";
import { errorMessage } from "@/lib/error-message";
import { SettingsFieldGroup } from "@/settings/SettingsFieldGroup";
import { updateSettings } from "@/settings/update-settings";
import { useSettings } from "@/settings/use-settings";
import { worktreesPathPreview } from "@/settings/worktrees-path-preview";
import { copy } from "@/ui-copy";

export function WorktreesSettings() {
  const { config, disabled } = useSettings();
  const [draft, setDraft] = useState<string | null>(null);
  const [home, setHome] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const text = copy.settings.worktrees.directory;

  useEffect(() => {
    let live = true;
    void homeDir().then(
      (path) => {
        if (live) setHome(path);
      },
      // Keep ~ as written when the configured home cannot be resolved.
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);

  if (!config) return null;
  const saved = config.worktrees.directory;
  const value = draft ?? saved ?? "";
  const candidate = value.trim() || null;
  const windows = /Windows/.test(navigator.userAgent);
  const preview = worktreesPathPreview(value, home, windows);

  async function commit(directory: string | null) {
    let previous: string | null = null;
    let changed = false;
    await updateSettings((latest) => {
      previous = latest.worktrees.directory;
      if (previous === directory) return latest;
      changed = true;
      return { ...latest, worktrees: { ...latest.worktrees, directory } };
    });
    setDraft(null);
    setError(null);
    if (!changed) return;
    toast.success(text.saved, {
      id: "worktree-folder-change",
      toasterId: "settings",
      action: {
        label: text.undo,
        onClick: () => {
          let undone = false;
          void updateSettings((latest) => {
            if (latest.worktrees.directory !== directory) return latest;
            undone = true;
            return {
              ...latest,
              worktrees: { ...latest.worktrees, directory: previous },
            };
          }).then(
            () =>
              undone
                ? toast.success(text.undone, { toasterId: "settings" })
                : toast.info(text.undoUnavailable, { toasterId: "settings" }),
            (failure: unknown) =>
              toast.error(friendlyConfigError(errorMessage(failure)), {
                toasterId: "settings",
              }),
          );
        },
      },
    });
  }

  async function attempt(action: () => Promise<void>) {
    setBusy(true);
    try {
      await action();
    } catch (failure) {
      setError(friendlyConfigError(errorMessage(failure)));
    } finally {
      setBusy(false);
    }
  }

  return (
    <SettingsFieldGroup title={text.group}>
      <form
        className="grid gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (!busy && !disabled && candidate !== saved)
            void attempt(() => commit(candidate));
        }}
      >
        <div className="grid gap-1">
          <Label htmlFor="worktrees-directory">{text.label}</Label>
          <p
            id="worktrees-directory-note"
            className="text-nested text-muted-foreground"
          >
            {text.hint}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Input
            id="worktrees-directory"
            value={value}
            placeholder={text.placeholder}
            disabled={busy || disabled}
            autoComplete="off"
            spellCheck={false}
            aria-invalid={error !== null}
            aria-describedby={
              error
                ? "worktrees-directory-note worktrees-directory-error"
                : "worktrees-directory-note"
            }
            className="min-w-36 flex-1 bg-background font-mono text-nested dark:bg-background"
            onChange={(event) => {
              setDraft(event.currentTarget.value);
              setError(null);
            }}
          />
          <Button
            type="button"
            variant="outline"
            disabled={busy || disabled}
            onClick={() =>
              void attempt(async () => {
                const chosen = await open({ directory: true, multiple: false });
                if (typeof chosen === "string") {
                  setDraft(chosen);
                  await commit(chosen);
                }
              })
            }
          >
            <FolderSimpleIcon aria-hidden />
            {text.browse}
          </Button>
          <Button
            type="submit"
            disabled={busy || disabled || saved === candidate}
          >
            {text.save}
          </Button>
          {value !== "" && (
            <Button
              type="button"
              variant="ghost"
              disabled={busy || disabled}
              onClick={() => {
                setDraft("");
                setError(null);
              }}
            >
              {text.clear}
            </Button>
          )}
        </div>
        {error && (
          <p
            id="worktrees-directory-error"
            role="alert"
            className="text-nested text-destructive"
          >
            {error}
          </p>
        )}
        <div className="grid gap-1 rounded-md border border-hairline bg-background px-3 py-2.5">
          <p className="text-nested font-medium">{text.preview}</p>
          <p
            id="worktrees-directory-preview"
            className="font-mono text-nested wrap-anywhere text-muted-foreground"
          >
            {preview ?? text.previewInvalid}
          </p>
        </div>
      </form>
    </SettingsFieldGroup>
  );
}
