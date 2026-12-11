import { useEffect, useId, useRef, useState } from "react";
import { BookOpenIcon } from "@phosphor-icons/react";

import type { ManagedBotSkill } from "@/bindings";
import {
  insertTriggerSkill,
  skillCompletionAt,
  type SkillCompletion,
} from "@/bots/triggers/trigger-skill-links";
import { Textarea } from "@/components/ui/textarea";
import { botTriggers as text } from "@/ui-copy/bot-triggers";

export function TriggerInstructions({
  value,
  onChange,
  skills,
  skillError,
  problem,
}: {
  value: string;
  onChange: (value: string) => void;
  skills: ManagedBotSkill[] | null;
  skillError: boolean;
  problem: string;
}) {
  const id = useId();
  const editor = useRef<HTMLTextAreaElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const pendingCaret = useRef<number | null>(null);
  const dismissedAt = useRef<{ value: string; caret: number } | null>(null);
  const [completion, setCompletion] = useState<SkillCompletion | null>(null);
  const [active, setActive] = useState(0);
  const candidates = completion
    ? (skills?.filter(
        ({ name, description }) =>
          name.includes(completion.query) ||
          description.toLowerCase().includes(completion.query),
      ) ?? [])
    : [];
  const selected = Math.min(active, Math.max(0, candidates.length - 1));
  const shownProblem = completion ? "" : problem;

  useEffect(() => {
    const el = editor.current;
    const caret = pendingCaret.current;
    if (el && caret !== null) {
      pendingCaret.current = null;
      el.focus();
      el.setSelectionRange(caret, caret);
    }
  }, [value]);

  useEffect(() => {
    const box = list.current;
    const option = box?.querySelector("[aria-selected=true]");
    if (!box || !option) return;
    const bounds = box.getBoundingClientRect();
    const row = option.getBoundingClientRect();
    if (row.top < bounds.top) box.scrollTop -= bounds.top - row.top;
    if (row.bottom > bounds.bottom) box.scrollTop += row.bottom - bounds.bottom;
  }, [selected, completion]);

  function locate(el: HTMLTextAreaElement, force = false) {
    if (
      !force &&
      dismissedAt.current?.value === el.value &&
      dismissedAt.current.caret === el.selectionStart
    )
      return;
    dismissedAt.current = null;
    const next =
      el.selectionStart === el.selectionEnd
        ? skillCompletionAt(el.value, el.selectionStart)
        : null;
    setCompletion(next);
    setActive(0);
  }

  function pick(skill: ManagedBotSkill) {
    if (!completion) return;
    const insert = insertTriggerSkill(value, completion, skill.name);
    dismissedAt.current = insert;
    if (value !== insert.value) pendingCaret.current = insert.caret;
    onChange(insert.value);
    setCompletion(null);
  }

  return (
    <div
      className="grid min-w-0 gap-1.5"
      data-trigger-skill-menu-open={completion ? "" : undefined}
    >
      <label
        htmlFor={id}
        className="text-meta font-medium text-muted-foreground"
      >
        {text.instructions}
      </label>
      <Textarea
        id={id}
        ref={editor}
        className="min-h-22"
        value={value}
        rows={3}
        required
        placeholder={text.instructionsPlaceholder}
        aria-describedby={`${id}-hint${shownProblem ? ` ${id}-error` : ""}`}
        aria-invalid={shownProblem ? true : undefined}
        aria-autocomplete="list"
        aria-controls={completion ? `${id}-skills` : undefined}
        aria-activedescendant={
          completion && candidates.length
            ? `${id}-skill-${selected}`
            : undefined
        }
        onChange={(event) => {
          onChange(event.currentTarget.value);
          locate(event.currentTarget);
        }}
        onClick={(event) => locate(event.currentTarget, true)}
        onSelect={(event) => locate(event.currentTarget)}
        onBlur={() => setCompletion(null)}
        onKeyDown={(event) => {
          if (!completion || event.nativeEvent.isComposing) return;
          if (event.key === "Escape") {
            event.preventDefault();
            dismissedAt.current = {
              value,
              caret: event.currentTarget.selectionStart,
            };
            setCompletion(null);
          } else if (
            candidates.length &&
            (event.key === "ArrowDown" || event.key === "ArrowUp")
          ) {
            event.preventDefault();
            const delta = event.key === "ArrowDown" ? 1 : -1;
            setActive(
              (selected + delta + candidates.length) % candidates.length,
            );
          } else if (
            candidates.length &&
            event.key === "Enter" &&
            !event.shiftKey
          ) {
            event.preventDefault();
            pick(candidates[selected]);
          }
        }}
      />
      {completion && (
        <div className="min-w-0 rounded-md border border-border bg-popover text-popover-foreground">
          {candidates.length === 0 && (
            <p
              role="status"
              className="px-2.5 py-2 text-meta text-muted-foreground"
            >
              {skillError
                ? text.skillError
                : !skills
                  ? text.loadingSkills
                  : skills.length
                    ? text.noMatchingSkills
                    : text.noEnabledSkills}
            </p>
          )}
          <ul
            ref={list}
            role="listbox"
            id={`${id}-skills`}
            aria-label={text.skillSuggestions}
            className="max-h-40 overflow-y-auto p-1 empty:hidden"
          >
            {candidates.map((skill, index) => (
              <li
                key={skill.name}
                id={`${id}-skill-${index}`}
                role="option"
                aria-selected={index === selected}
                className="flex min-w-0 cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-nested aria-selected:bg-accent aria-selected:text-accent-foreground"
                onPointerMove={() => setActive(index)}
                onPointerDown={(event) => event.preventDefault()}
                onClick={() => pick(skill)}
              >
                <BookOpenIcon
                  aria-hidden="true"
                  className="size-4 shrink-0 text-muted-foreground"
                />
                <span className="grid min-w-0 gap-0.5">
                  <span className="truncate font-medium">{skill.name}</span>
                  <span className="truncate text-meta text-muted-foreground">
                    {skill.description}
                  </span>
                </span>
              </li>
            ))}
          </ul>
        </div>
      )}
      <p id={`${id}-hint`} className="text-meta text-muted-foreground">
        {text.insertSkillHint}
      </p>
      {shownProblem && (
        <p
          id={`${id}-error`}
          role="alert"
          className="text-meta text-destructive"
        >
          {shownProblem}
        </p>
      )}
    </div>
  );
}
