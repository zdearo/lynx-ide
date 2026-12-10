import { useRef, useState } from "react";
import { ImageIcon } from "@phosphor-icons/react";

import type { SidebarIconKind } from "@/bindings";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { errorMessage } from "@/lib/error-message";
import { SidebarIconGlyph } from "@/sidebar-icons/SidebarEntityIcon";
import {
  saveSidebarIcon,
  useSidebarIcon,
} from "@/sidebar-icons/sidebar-icon-store";
import {
  ICON_ACCEPT,
  prepareSidebarIcon,
} from "@/sidebar-icons/square-thumbnail";
import { sidebarIconCopy as copy } from "@/ui-copy/sidebar-icons";

export function SidebarIconDialog({
  kind,
  id,
  name,
  onClose,
  onRestoreFocus,
}: {
  kind: SidebarIconKind;
  id: string;
  name: string;
  onClose: () => void;
  onRestoreFocus: () => void;
}) {
  const saved = useSidebarIcon(kind, id);
  // Undefined: no edit yet. Null: the user picked the built-in icon.
  const [draft, setDraft] = useState<string | null>();
  const [busy, setBusy] = useState<"reading" | "saving">();
  const [error, setError] = useState<string>();
  const input = useRef<HTMLInputElement>(null);
  const preview = draft === undefined ? saved : draft;
  const changed = draft !== undefined && draft !== (saved ?? null);

  async function pick(file: File) {
    if (busy) return;
    setError(undefined);
    setBusy("reading");
    try {
      setDraft(await prepareSidebarIcon(file));
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setBusy(undefined);
    }
  }

  async function save() {
    if (!changed || busy || draft === undefined) return;
    setBusy("saving");
    setError(undefined);
    try {
      await saveSidebarIcon(kind, id, draft);
      onClose();
    } catch (failure) {
      setError(errorMessage(failure));
      setBusy(undefined);
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && busy !== "saving") onClose();
      }}
    >
      <DialogContent
        showCloseButton={false}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          onRestoreFocus();
        }}
      >
        <DialogHeader>
          <DialogTitle>{copy.title}</DialogTitle>
          <DialogDescription>{copy.description(name)}</DialogDescription>
        </DialogHeader>
        <div className="flex items-center gap-4">
          <SidebarIconGlyph
            data={preview}
            kind={kind}
            previewLabel={copy.preview}
          />
          <div className="grid min-w-0 gap-2">
            <div className="flex flex-wrap gap-1">
              <Button
                variant="outline"
                size="sm"
                disabled={!!busy}
                onClick={() => input.current?.click()}
              >
                <ImageIcon />
                {preview ? copy.replace : copy.choose}
              </Button>
              {preview && (
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={!!busy}
                  onClick={() => {
                    setError(undefined);
                    setDraft(null);
                  }}
                >
                  {copy.reset}
                </Button>
              )}
            </div>
            <p className="text-meta text-muted-foreground">{copy.help}</p>
          </div>
          <input
            ref={input}
            type="file"
            accept={ICON_ACCEPT}
            aria-label={copy.choose}
            className="hidden"
            onChange={(event) => {
              const file = event.currentTarget.files?.[0];
              event.currentTarget.value = "";
              if (file) void pick(file);
            }}
          />
        </div>
        {busy === "reading" && <p role="status">{copy.preparing}</p>}
        {error && (
          <p role="alert" className="text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <Button
            variant="outline"
            disabled={busy === "saving"}
            onClick={onClose}
          >
            {copy.cancel}
          </Button>
          <Button disabled={!changed || !!busy} onClick={() => void save()}>
            {busy === "saving" ? copy.saving : copy.save}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
