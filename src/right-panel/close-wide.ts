import { useEditorStore } from "@/editor/editor-store";
import { useRightPanelStore } from "@/right-panel/right-panel-store";

/** Gives the workspace back its whole centre: what was expanded and the file it had opened. */
export function closeWide(path: string | null) {
  useRightPanelStore.getState().expandSection(null);
  if (path) useEditorStore.getState().show(path, null);
}
