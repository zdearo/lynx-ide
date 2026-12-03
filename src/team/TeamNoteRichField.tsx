import {
  ArrowBendUpLeftIcon,
  ArrowBendUpRightIcon,
  BracketsAngleIcon,
  CheckSquareOffsetIcon,
  CodeIcon,
  LinkSimpleIcon,
  ListBulletsIcon,
  ListNumbersIcon,
  QuotesIcon,
  TextBolderIcon,
  TextHTwoIcon,
  TextItalicIcon,
} from "@phosphor-icons/react";
import { Editor } from "@tiptap/core";
import { TaskItem, TaskList } from "@tiptap/extension-list";
import { Placeholder } from "@tiptap/extension-placeholder";
import { Markdown } from "@tiptap/markdown";
import StarterKit from "@tiptap/starter-kit";
import { useLayoutEffect, useRef, useState } from "react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { preservesNoteMarkdown } from "@/team/team-note-markdown";
import { copy } from "@/ui-copy";

import "./team-note-rich.css";

const text = copy.team.note.rich;

type FormatButton = {
  name: string;
  icon: typeof TextBolderIcon;
  active?: (editor: Editor) => boolean;
  run: (editor: Editor) => void;
};

const format: readonly FormatButton[] = [
  {
    name: text.heading,
    icon: TextHTwoIcon,
    active: (editor) => editor.isActive("heading"),
    run: (editor) =>
      void editor.chain().focus().toggleHeading({ level: 2 }).run(),
  },
  {
    name: text.bold,
    icon: TextBolderIcon,
    active: (editor) => editor.isActive("bold"),
    run: (editor) => void editor.chain().focus().toggleBold().run(),
  },
  {
    name: text.italic,
    icon: TextItalicIcon,
    active: (editor) => editor.isActive("italic"),
    run: (editor) => void editor.chain().focus().toggleItalic().run(),
  },
  {
    name: text.bullets,
    icon: ListBulletsIcon,
    active: (editor) => editor.isActive("bulletList"),
    run: (editor) => void editor.chain().focus().toggleBulletList().run(),
  },
  {
    name: text.numbered,
    icon: ListNumbersIcon,
    active: (editor) => editor.isActive("orderedList"),
    run: (editor) => void editor.chain().focus().toggleOrderedList().run(),
  },
  {
    name: text.checklist,
    icon: CheckSquareOffsetIcon,
    active: (editor) => editor.isActive("taskList"),
    run: (editor) => void editor.chain().focus().toggleTaskList().run(),
  },
  {
    name: text.quote,
    icon: QuotesIcon,
    active: (editor) => editor.isActive("blockquote"),
    run: (editor) => void editor.chain().focus().toggleBlockquote().run(),
  },
  {
    name: text.code,
    icon: CodeIcon,
    active: (editor) => editor.isActive("code"),
    run: (editor) => void editor.chain().focus().toggleCode().run(),
  },
];

const surfaceClass =
  "team-note-rich-content min-h-32 bg-background px-3 py-2 text-nested leading-relaxed outline-none wrap-anywhere";

export function TeamNoteRichField({
  label,
  value,
  onChange,
  onSave,
  readOnly = false,
  autoFocus = false,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  onSave: () => void;
  readOnly?: boolean;
  autoFocus?: boolean;
}) {
  const [mode, setMode] = useState<"visual" | "source">("visual");
  const [unsupported, setUnsupported] = useState(false);
  const [editingLink, setEditingLink] = useState(false);
  const [href, setHref] = useState("");
  const [instance, setInstance] = useState<Editor | null>(null);
  const [, refresh] = useState(0);
  const host = useRef<HTMLDivElement>(null);
  const editor = useRef<Editor | null>(null);
  const source = useRef<HTMLTextAreaElement>(null);
  const latest = useRef({ label, value, onChange, autoFocus, readOnly });
  useLayoutEffect(() => {
    latest.current = { label, value, onChange, autoFocus, readOnly };
  }, [label, value, onChange, autoFocus, readOnly]);

  useLayoutEffect(() => {
    if (mode !== "visual" || !host.current) return;
    const initial = latest.current;
    const instance = new Editor({
      element: host.current,
      extensions: [
        StarterKit.configure({
          link: {
            openOnClick: false,
            defaultProtocol: "https",
            isAllowedUri: (uri, ctx) =>
              /^(?:https?:\/\/|mailto:)/i.test(uri) && ctx.defaultValidate(uri),
          },
        }),
        TaskList,
        TaskItem.configure({ nested: true }),
        Placeholder.configure({ placeholder: text.placeholder }),
        Markdown.configure({ markedOptions: { gfm: true } }),
      ],
      content: initial.value,
      contentType: "markdown",
      editable: !initial.readOnly,
      autofocus: initial.autoFocus ? "end" : false,
      editorProps: {
        attributes: {
          "aria-label": initial.label,
          "aria-multiline": "true",
          role: "textbox",
          class: surfaceClass,
        },
      },
      onUpdate: ({ editor }) => latest.current.onChange(editor.getMarkdown()),
      onSelectionUpdate: () => refresh((value) => value + 1),
      onTransaction: ({ transaction }) => {
        if (transaction.docChanged || transaction.storedMarksSet)
          refresh((value) => value + 1);
      },
    });
    if (!preservesNoteMarkdown(initial.value, instance.getMarkdown())) {
      instance.destroy();
      // First show raw Markdown rather than rendering a document with missing blocks.
      queueMicrotask(() => {
        setUnsupported(true);
        setMode("source");
      });
      return;
    }

    editor.current = instance;
    queueMicrotask(() => {
      if (!instance.isDestroyed) setInstance(instance);
    });
    return () => {
      editor.current = null;
      instance.destroy();
    };
  }, [mode]);

  useLayoutEffect(() => {
    editor.current?.setEditable(!readOnly, false);
  }, [readOnly]);

  function setLink() {
    const instance = editor.current;
    const normalized = href.trim();
    if (!instance || !/^(?:https?:\/\/|mailto:)\S+$/i.test(normalized)) return;
    const selection = instance.state.selection;
    if (selection.empty && !instance.isActive("link")) {
      instance
        .chain()
        .focus()
        .insertContent({
          type: "text",
          text: normalized,
          marks: [{ type: "link", attrs: { href: normalized } }],
        })
        .run();
    } else {
      instance
        .chain()
        .focus()
        .extendMarkRange("link")
        .setLink({ href: normalized })
        .run();
    }
    setEditingLink(false);
  }

  // Formatting state lives in ProseMirror; capture it when transactions move the cursor or change marks.
  return (
    <div
      className="min-w-0 overflow-hidden rounded-md border border-input focus-within:border-ring"
      onKeyDown={(event) => {
        if (event.key === "Escape") event.stopPropagation();
        if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
          event.preventDefault();
          onSave();
        }
      }}
    >
      <div
        className="flex flex-wrap items-center gap-0.5 border-b border-hairline bg-sidebar p-1"
        role="group"
        aria-label={text.format}
      >
        {mode === "visual" && (
          <>
            {format.map(({ name, icon: Icon, active, run }) => (
              <TooltipIconButton
                key={name}
                label={name}
                size="icon-xs"
                disabled={readOnly || !instance}
                aria-pressed={instance ? active?.(instance) : undefined}
                className="aria-pressed:bg-muted"
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => instance && run(instance)}
              >
                <Icon />
              </TooltipIconButton>
            ))}
            <TooltipIconButton
              label={text.link}
              size="icon-xs"
              disabled={readOnly || !instance}
              aria-expanded={editingLink}
              aria-pressed={instance?.isActive("link")}
              className="aria-pressed:bg-muted"
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => {
                setHref(String(instance?.getAttributes("link").href ?? ""));
                setEditingLink(!editingLink);
              }}
            >
              <LinkSimpleIcon />
            </TooltipIconButton>
            <TooltipIconButton
              label={text.undo}
              size="icon-xs"
              disabled={readOnly || !instance?.can().undo()}
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => instance?.chain().focus().undo().run()}
            >
              <ArrowBendUpLeftIcon />
            </TooltipIconButton>
            <TooltipIconButton
              label={text.redo}
              size="icon-xs"
              disabled={readOnly || !instance?.can().redo()}
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => instance?.chain().focus().redo().run()}
            >
              <ArrowBendUpRightIcon />
            </TooltipIconButton>
          </>
        )}
        <Button
          type="button"
          variant="ghost"
          size="xs"
          aria-pressed={mode === "source"}
          className="ml-auto shrink-0"
          disabled={readOnly}
          onClick={() => {
            setUnsupported(false);
            setEditingLink(false);
            if (mode === "visual") {
              setInstance(null);
              setMode("source");
              requestAnimationFrame(() => source.current?.focus());
            } else setMode("visual");
          }}
        >
          <BracketsAngleIcon />{" "}
          {mode === "source" ? text.visual : text.markdown}
        </Button>
      </div>
      {editingLink && mode === "visual" && (
        <div className="flex flex-wrap gap-1.5 border-b border-hairline p-1.5">
          <Input
            aria-label={text.address}
            placeholder={text.addressPlaceholder}
            value={href}
            className="min-w-0 flex-1 text-nested"
            onChange={(event) => setHref(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || event.ctrlKey || event.metaKey)
                return;
              event.preventDefault();
              setLink();
            }}
            autoFocus
          />
          <Button
            type="button"
            size="xs"
            disabled={!/^(?:https?:\/\/|mailto:)\S+$/i.test(href.trim())}
            onClick={setLink}
          >
            {text.applyLink}
          </Button>
          {instance?.isActive("link") && (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              onClick={() => {
                instance
                  .chain()
                  .focus()
                  .extendMarkRange("link")
                  .unsetLink()
                  .run();
                setEditingLink(false);
              }}
            >
              {text.removeLink}
            </Button>
          )}
        </div>
      )}
      {mode === "visual" ? (
        <div ref={host} />
      ) : (
        <>
          {unsupported && (
            <p
              role="status"
              className="border-b border-hairline px-2 py-1.5 text-meta text-muted-foreground"
            >
              {text.unsupported}
            </p>
          )}
          <Textarea
            ref={source}
            value={value}
            onChange={(event) => onChange(event.target.value)}
            readOnly={readOnly}
            aria-label={label}
            placeholder={text.placeholder}
            autoFocus={autoFocus}
            className="min-h-32 resize-y rounded-none border-none bg-background px-3 py-2 font-mono text-nested focus-visible:ring-0"
          />
        </>
      )}
    </div>
  );
}
