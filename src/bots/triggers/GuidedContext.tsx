import { useState } from "react";
import { CheckSquareIcon, SquareIcon } from "@phosphor-icons/react";

import {
  guidedContextFields,
  maxWebhookContextFields,
  pathInExampleLabel,
} from "@/bots/triggers/webhook-payload-model";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { webhookPayloadCopy as text } from "@/ui-copy/webhook-payload";

const hint = "text-meta leading-relaxed text-muted-foreground";

export function GuidedContext({
  paths,
  selected,
  onChange,
}: {
  paths: readonly string[];
  selected: string[];
  onChange: (paths: string[]) => void;
}) {
  const [search, setSearch] = useState("");
  const choices = guidedContextFields(paths, selected);
  const query = search.trim().toLowerCase();
  const matches = choices.filter(
    ({ path }) =>
      pathInExampleLabel(path).toLowerCase().includes(query) ||
      path.toLowerCase().includes(query),
  );
  return (
    <>
      <div className="flex flex-wrap items-baseline justify-between gap-1.5">
        <p className={hint}>{text.guidedContextHelp}</p>
        <span className={hint}>{text.fieldsSelected(selected.length)}</span>
      </div>
      {choices.length > 6 && (
        <Input
          aria-label={text.searchFields}
          placeholder={text.searchFields}
          value={search}
          onChange={(event) => setSearch(event.currentTarget.value)}
        />
      )}
      {matches.length ? (
        <ul
          className="grid max-h-40 min-w-0 grid-cols-1 gap-1 overflow-y-auto p-0.5 sm:grid-cols-2"
          aria-label={text.steps.context}
        >
          {matches.map(({ path, present }) => {
            const checked = selected.includes(path);
            const Icon = checked ? CheckSquareIcon : SquareIcon;
            return (
              <li className="min-w-0" key={path}>
                <Button
                  type="button"
                  size="sm"
                  variant={checked ? "secondary" : "outline"}
                  aria-pressed={checked}
                  disabled={
                    !checked && selected.length >= maxWebhookContextFields
                  }
                  className="h-auto min-h-8 w-full justify-start gap-1.5 px-2 py-1.5 text-left"
                  onClick={() =>
                    onChange(
                      checked
                        ? selected.filter((item) => item !== path)
                        : [...selected, path],
                    )
                  }
                >
                  <Icon
                    aria-hidden="true"
                    className="size-4 shrink-0 text-muted-foreground"
                    weight={checked ? "fill" : "regular"}
                  />
                  <span className="grid min-w-0 gap-0.5">
                    <span className="truncate text-nested" title={path}>
                      {pathInExampleLabel(path)}
                    </span>
                    {!present && (
                      <span className={hint}>{text.notInExample}</span>
                    )}
                  </span>
                </Button>
              </li>
            );
          })}
        </ul>
      ) : (
        <p className={hint}>
          {query ? text.noMatchingFields : text.noContextFields}
        </p>
      )}
    </>
  );
}
