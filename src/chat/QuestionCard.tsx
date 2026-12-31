import { useId, useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { InboxQuestion } from "@/inbox/inbox-items";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

import { useChatStore } from "./chat-store";

/** The agent's question: pick from its options or write another answer, then send all at once. */
export function QuestionCard({
  chat,
  item,
}: {
  chat: string;
  item: InboxQuestion;
}) {
  const [picked, setPicked] = useState<string[][]>(() =>
    item.questions.map(() => []),
  );
  const [other, setOther] = useState<string[]>(() =>
    item.questions.map(() => ""),
  );
  const name = useId();
  const answers = item.questions.map((question, index) => {
    const written = other[index]!.trim();
    if (!written) return picked[index]!;
    return question.multiple ? [...picked[index]!, written] : [written];
  });
  const complete = answers.every((answer) => answer.length > 0);

  const toggle = (index: number, label: string, multiple: boolean) => {
    setPicked((all) =>
      all.map((own, at) => {
        if (at !== index) return own;
        if (!multiple) return [label];
        return own.includes(label)
          ? own.filter((entry) => entry !== label)
          : [...own, label];
      }),
    );
    if (!multiple)
      setOther((all) => all.map((text, at) => (at === index ? "" : text)));
  };

  return (
    <form
      data-chat-ask={item.id}
      className="grid grid-cols-1 gap-3 rounded-lg bg-card p-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (complete) useChatStore.getState().reply(chat, item.id, answers);
      }}
    >
      {item.questions.map((question, index) => (
        <fieldset key={index} className="grid grid-cols-1 gap-1">
          <legend className="pb-1 font-medium">{question.question}</legend>
          {question.options.map((option) => {
            const on = picked[index]!.includes(option.label);
            return (
              <label
                key={option.label}
                className={cn(
                  "flex cursor-pointer items-start gap-2 rounded-md px-2 py-1 has-focus-visible:ring-2 has-focus-visible:ring-ring",
                  on ? "bg-muted" : "hover:bg-muted/50",
                )}
              >
                <input
                  type={question.multiple ? "checkbox" : "radio"}
                  name={`${name}-${index}`}
                  checked={on}
                  onChange={() =>
                    toggle(index, option.label, question.multiple)
                  }
                  className="mt-1 accent-primary"
                />
                <span className="min-w-0">
                  {option.label}
                  {option.description && (
                    <span className="block text-meta text-muted-foreground">
                      {option.description}
                    </span>
                  )}
                </span>
              </label>
            );
          })}
          <Input
            aria-label={copy.chat.otherAnswer(question.question)}
            placeholder={copy.chat.otherPlaceholder}
            value={other[index]}
            onChange={(event) => {
              const { value } = event.target;
              setOther((all) =>
                all.map((text, at) => (at === index ? value : text)),
              );
              if (!question.multiple)
                setPicked((all) =>
                  all.map((own, at) => (at === index ? [] : own)),
                );
            }}
          />
        </fieldset>
      ))}
      <Button
        type="submit"
        size="sm"
        className="justify-self-start"
        disabled={!complete}
      >
        {copy.chat.sendAnswer}
      </Button>
    </form>
  );
}
