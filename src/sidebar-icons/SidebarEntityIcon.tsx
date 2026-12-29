import {
  BookBookmarkIcon,
  PlugsConnectedIcon,
  StackIcon,
} from "@phosphor-icons/react";

import type { SidebarIconKind } from "@/bindings";
import { cn } from "@/lib/utils";
import { useSidebarIcon } from "@/sidebar-icons/sidebar-icon-store";

const FALLBACKS = {
  project: BookBookmarkIcon,
  host: PlugsConnectedIcon,
  workspace: StackIcon,
};

export function SidebarIconGlyph({
  kind,
  data,
  previewLabel,
}: {
  kind: SidebarIconKind;
  data?: string | null;
  previewLabel?: string;
}) {
  const Fallback = FALLBACKS[kind];
  const preview = previewLabel !== undefined;
  return (
    <span
      role={preview ? "img" : undefined}
      aria-label={previewLabel}
      aria-hidden={preview ? undefined : true}
      data-sidebar-icon
      className={cn(
        "relative grid shrink-0 place-items-center overflow-hidden",
        preview ? "size-16 rounded-[12px]" : "size-4 rounded-[3px]",
        (data || preview) &&
          "bg-muted/60 after:pointer-events-none after:absolute after:inset-0 after:rounded-[inherit] after:border after:border-foreground/15 after:content-['']",
      )}
    >
      {data ? (
        <img
          alt=""
          draggable={false}
          className="block size-full object-cover"
          src={`data:image/png;base64,${data}`}
        />
      ) : (
        <Fallback
          aria-hidden
          className={cn(
            preview ? "size-7" : "size-3.5",
            "text-muted-foreground",
          )}
        />
      )}
    </span>
  );
}

export function SidebarEntityIcon({
  kind,
  id,
}: {
  kind: SidebarIconKind;
  id: string;
}) {
  return <SidebarIconGlyph kind={kind} data={useSidebarIcon(kind, id)} />;
}
