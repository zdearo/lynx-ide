import { useEffect, type RefObject } from "react";
import type { Compartment } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { loadLanguage, type LanguageName } from "@/editor/file-language";

/** Reconfigure only the parser: never recreate a view or touch its text/undo history. */
export function useHighlightLanguage(
  views: RefObject<readonly EditorView[]>,
  compartment: Compartment,
  name: LanguageName | null,
  viewRevision: unknown,
) {
  useEffect(() => {
    const current = views.current;
    let cancelled = false;
    for (const view of current) {
      view.dispatch({
        effects: compartment.reconfigure(
          EditorView.editorAttributes.of({ "data-language": "plain" }),
        ),
      });
    }
    if (name) {
      void loadLanguage(name)
        .then((language) => {
          if (cancelled) return;
          for (const view of current) {
            view.dispatch({
              effects: compartment.reconfigure([
                language,
                EditorView.editorAttributes.of({ "data-language": name }),
              ]),
            });
          }
        })
        .catch(() => {
          // A mode that fails to load must never stop the user from editing the file.
        });
    }
    return () => {
      cancelled = true;
    };
  }, [views, compartment, name, viewRevision]);
}
