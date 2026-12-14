import { useEffect, useRef } from "react";
import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
} from "@codemirror/commands";
import { bracketMatching, indentOnInput } from "@codemirror/language";
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search";
import { Compartment, EditorState } from "@codemirror/state";
import {
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from "@codemirror/view";

import {
  AUTOSAVE_DELAY_MS,
  autosaveSlot,
  clearDetachedDocument,
  getDocument,
  setDocument,
  setLiveDocument,
  takeAutosaveRequest,
  takeDocumentPosition,
} from "@/editor/editor-documents";
import { editorHighlight, editorTheme } from "@/editor/editor-theme";
import { copy } from "@/ui-copy";
import type { LanguageName } from "@/editor/file-language";
import { useHighlightLanguage } from "@/editor/use-highlight-language";

interface CodeEditorProps {
  /** Where this file's state is kept while another one is on screen. */
  documentId: string;
  path: string;
  languageName: LanguageName | null;
  revision: number;
  /** The text to start from when the file has no kept state. */
  text: string;
  onChange: () => void;
  onSave: (text: string) => void;
  /** Called after a pause in typing, when the view loses focus, and when the view goes away. */
  onAutosave: (text: string) => void;
}

// One compartment for every file: a kept state still finds its language slot.
const language = new Compartment();

/** One CodeMirror view for one file. Its state outlives it in `editor-documents`. */
export function CodeEditor({
  documentId,
  path,
  languageName,
  revision,
  text,
  onChange,
  onSave,
  onAutosave,
}: CodeEditorProps) {
  const host = useRef<HTMLDivElement>(null);
  const views = useRef<readonly EditorView[]>([]);
  // The callbacks change on every render; the view is built once and reads them from here.
  const handlers = useRef({ onChange, onSave, onAutosave });
  useEffect(() => {
    handlers.current = { onChange, onSave, onAutosave };
  });

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    clearDetachedDocument(documentId);

    const slot = autosaveSlot(documentId);
    const cancelAutosave = () => {
      clearTimeout(slot.timer);
      slot.timer = undefined;
    };
    const scheduleAutosave = (doc: string) => {
      if (slot.suspended) return;
      clearTimeout(slot.timer);
      slot.timer = setTimeout(() => {
        slot.timer = undefined;
        if (!slot.suspended) slot.save(doc);
      }, AUTOSAVE_DELAY_MS);
    };
    // Writes now if a write is waiting for the pause to end.
    const flush = () => {
      if (slot.suspended || slot.timer === undefined || !slot.view) return;
      cancelAutosave();
      slot.save(slot.view.state.doc.toString());
    };

    const found = getDocument(documentId);
    const kept = found?.revision === revision ? found : undefined;
    const state =
      kept?.state ??
      EditorState.create({
        doc: text,
        extensions: [
          lineNumbers(),
          highlightActiveLineGutter(),
          highlightActiveLine(),
          history(),
          drawSelection(),
          indentOnInput(),
          bracketMatching(),
          highlightSelectionMatches(),
          EditorView.contentAttributes.of({
            "aria-label": copy.editor.label(path.split("/").pop() ?? path),
          }),
          editorTheme,
          editorHighlight,
          language.of([]),
          keymap.of([
            {
              key: "Mod-s",
              preventDefault: true,
              run: (view) => {
                cancelAutosave();
                handlers.current.onSave(view.state.doc.toString());
                return true;
              },
            },
            ...defaultKeymap,
            ...historyKeymap,
            ...searchKeymap,
            indentWithTab,
          ]),
          EditorView.updateListener.of((update) => {
            if (!update.docChanged) return;
            handlers.current.onChange();
            scheduleAutosave(update.state.doc.toString());
          }),
          EditorView.domEventHandlers({
            blur: () => {
              flush();
            },
          }),
        ],
      });

    const current = new EditorView({ state, parent });
    views.current = [current];
    slot.view = current;
    slot.save = (text) => handlers.current.onAutosave(text);
    const position = takeDocumentPosition(documentId);
    if (kept?.scroll) current.dispatch({ effects: kept.scroll });
    if (position?.selection) {
      const max = current.state.doc.length;
      const anchor = Math.max(0, Math.min(position.selection.anchor, max));
      const head = Math.max(0, Math.min(position.selection.head, max));
      current.dispatch({ selection: { anchor, head } });
    }
    setLiveDocument(documentId, () => ({
      text: current.state.doc.toString(),
      position: {
        selection: {
          anchor: current.state.selection.main.anchor,
          head: current.state.selection.main.head,
        },
        scroll: {
          top: current.scrollDOM.scrollTop,
          left: current.scrollDOM.scrollLeft,
        },
      },
    }));
    current.focus();
    if (position?.scroll) {
      current.scrollDOM.scrollTop = position.scroll.top;
      current.scrollDOM.scrollLeft = position.scroll.left;
    }
    if (takeAutosaveRequest(documentId)) {
      scheduleAutosave(current.state.doc.toString());
    }

    return () => {
      views.current = [];
      flush();
      slot.view = undefined;
      setLiveDocument(documentId, null);
      setDocument(documentId, {
        state: current.state,
        scroll: current.scrollSnapshot(),
        revision,
        position: {
          selection: {
            anchor: current.state.selection.main.anchor,
            head: current.state.selection.main.head,
          },
          scroll: {
            top: current.scrollDOM.scrollTop,
            left: current.scrollDOM.scrollLeft,
          },
        },
      });
      current.destroy();
    };
    // The parent remounts this for a reload (new `key`), so only the file matters here.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [documentId, path, revision]);

  useHighlightLanguage(
    views,
    language,
    languageName,
    JSON.stringify([documentId, path, revision]),
  );

  return <div ref={host} className="h-full min-h-0" data-editor={path} />;
}
