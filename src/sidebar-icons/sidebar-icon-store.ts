import { useEffect } from "react";
import { create } from "zustand";

import { commands, type SidebarIconKind } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";

const MAX_BATCH = 32;
// An undefined entry hasn't loaded yet; null means use the built-in icon.
const useIcons = create<Record<string, string | null | undefined>>(() => ({}));
const pending = {
  project: new Set<string>(),
  host: new Set<string>(),
  workspace: new Set<string>(),
};
const inFlight = new Set<string>();
let scheduled = false;

function flush() {
  scheduled = false;
  for (const kind of ["project", "host", "workspace"] as const) {
    const ids = [...pending[kind]];
    pending[kind].clear();
    for (let start = 0; start < ids.length; start += MAX_BATCH) {
      const batch = ids
        .slice(start, start + MAX_BATCH)
        .filter((id) => useIcons.getState()[key(kind, id)] === undefined);
      if (!batch.length) continue;
      for (const id of batch) inFlight.add(key(kind, id));
      void unwrap(commands.sidebarIconsGet(kind, batch))
        .then(
          (icons) => {
            useIcons.setState((state) => {
              const patch: Record<string, string | null> = {};
              for (const id of batch) {
                const slot = key(kind, id);
                // A slow list response must not overwrite an icon just saved.
                if (state[slot] === undefined) patch[slot] = icons[id] ?? null;
              }
              return patch;
            });
          },
          () => {
            // Icons are optional. A later visit can retry; navigation still works.
          },
        )
        .finally(() => {
          for (const id of batch) inFlight.delete(key(kind, id));
        });
    }
  }
}

function key(kind: SidebarIconKind, id: string) {
  return `${kind}:${id}`;
}

function scheduleRead(kind: SidebarIconKind, id: string) {
  const slot = key(kind, id);
  if (inFlight.has(slot) || useIcons.getState()[slot] !== undefined) return;
  pending[kind].add(id);
  if (scheduled) return;
  scheduled = true;
  queueMicrotask(flush);
}

export function useSidebarIcon(kind: SidebarIconKind, id: string) {
  const data = useIcons((state) => state[key(kind, id)]);
  useEffect(() => scheduleRead(kind, id), [kind, id]);
  return data;
}

export async function saveSidebarIcon(
  kind: SidebarIconKind,
  id: string,
  data: string | null,
) {
  const saved = await unwrap(commands.sidebarIconSave(kind, id, data));
  useIcons.setState({ [key(kind, id)]: saved });
}

export function forgetSidebarIcon(kind: SidebarIconKind, id: string) {
  useIcons.setState({ [key(kind, id)]: null });
}
