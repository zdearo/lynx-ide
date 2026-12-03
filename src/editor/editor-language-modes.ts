import { create } from "zustand";
import { documentKey } from "@/editor/editor-documents";
import type { LanguageMode } from "@/editor/file-language";

interface EditorLanguageModes {
  modes: Record<string, Exclude<LanguageMode, "auto">>;
  setMode: (worktree: string, path: string, mode: LanguageMode) => void;
}

// Session-local and per worktree; editor and review tabs for the same file share this preference.
export const useEditorLanguageModes = create<EditorLanguageModes>((set) => ({
  modes: {},
  setMode: (worktree, path, mode) =>
    set((state) => {
      const key = documentKey(worktree, path);
      if ((state.modes[key] ?? "auto") === mode) return state;
      const modes = { ...state.modes };
      if (mode === "auto") delete modes[key];
      else modes[key] = mode;
      return { modes };
    }),
}));

export function useEditorLanguageMode(
  worktree: string,
  path: string,
): LanguageMode {
  return useEditorLanguageModes(
    (state) => state.modes[documentKey(worktree, path)] ?? "auto",
  );
}
