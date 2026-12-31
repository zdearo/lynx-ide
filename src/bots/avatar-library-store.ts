import { create } from "zustand";

import { commands, type AvatarKind, type SavedLook } from "@/bindings";
import {
  readColor,
  readMood,
  readShape,
  type AvatarLibrary,
} from "@/bots/bot-face";
import { useBotsStore } from "@/bots/bots-store";
import { unwrap } from "@/lib/ipc-result";

interface LibraryState {
  /** The custom looks of this computer by id, checked again here. */
  library: AvatarLibrary;
  /** Reads them again: a command line may have changed the folders. */
  load: () => Promise<void>;
  /** Returns the id it was saved as. */
  save: (
    kind: AvatarKind,
    definition: object,
    replace: boolean,
  ) => Promise<string>;
  remove: (kind: AvatarKind, id: string) => Promise<void>;
}

function parse<T>(
  list: readonly SavedLook[],
  read: (text: string) => T | null,
) {
  const entries: Record<string, T> = {};
  for (const { id, definition } of list) {
    const value = read(definition);
    if (value) entries[id] = value;
    else console.warn(`ignored avatar entry ${id}`);
  }
  return entries;
}

const read = (kind: AvatarKind) => unwrap(commands.avatarList(kind));

export const useAvatarLibraryStore = create<LibraryState>((set, get) => ({
  library: { shapes: {}, moods: {}, colors: {} },
  async load() {
    try {
      const [shapes, moods, colors] = await Promise.all([
        read("shape"),
        read("mood"),
        read("color"),
      ]);
      const next: AvatarLibrary = {
        shapes: parse(shapes, (text) => {
          const shape = readShape(text);
          return shape.ok ? shape.value : null;
        }),
        moods: parse(moods, readMood),
        colors: parse(colors, readColor),
      };
      // Unchanged, the avatars keep the definitions they already drew.
      if (JSON.stringify(next) !== JSON.stringify(get().library))
        set({ library: next });
    } catch (error) {
      console.warn("could not read the avatar library", error);
    }
  },
  async save(kind, definition, replace) {
    const saved = await unwrap(
      commands.avatarSave(kind, JSON.stringify(definition), replace),
    );
    await get().load();
    // The bots wearing a replaced entry carry the new one.
    if (replace) await useBotsStore.getState().load();
    return saved.id;
  },
  async remove(kind, id) {
    await unwrap(commands.avatarDelete(kind, id));
    await get().load();
    await useBotsStore.getState().load();
  },
}));

let watching = false;

/** The first face on screen reads the library; coming back to the window reads it again. */
export function watchAvatarLibrary() {
  if (watching) return;
  watching = true;
  const load = () => void useAvatarLibraryStore.getState().load();
  window.addEventListener("focus", load);
  load();
}
