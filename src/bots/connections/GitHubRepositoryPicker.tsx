import { useState } from "react";
import { CheckIcon, GitBranchIcon } from "@phosphor-icons/react";

import type { CatalogRepositoryView } from "@/bindings";
import { CaretDownIcon } from "@/components/icons/line-icons";
import { Button } from "@/components/ui/button";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { botCatalog } from "@/ui-copy/bot-catalog";

const text = botCatalog.account;

export function GitHubRepositoryPicker({
  id,
  value,
  repositories,
  disabled,
  onChange,
}: {
  id: string;
  value: string;
  repositories: CatalogRepositoryView[];
  disabled: boolean;
  onChange: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const selected = repositories.find((repo) => repo.id === value);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          id={id}
          type="button"
          variant="outline"
          role="combobox"
          aria-expanded={open}
          disabled={disabled}
          className="w-full min-w-0 justify-between font-normal"
        >
          <span className="flex min-w-0 items-center gap-2">
            <GitBranchIcon
              aria-hidden="true"
              className="text-muted-foreground"
            />
            <span className="truncate">
              {selected?.label ?? text.selectRepository}
            </span>
          </span>
          <CaretDownIcon className="text-muted-foreground" />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="start"
        className="w-(--radix-popover-trigger-width) overflow-hidden"
      >
        <Command
          label={text.searchRepositories}
          filter={(id, query, names) => {
            const haystack = (names?.[0] ?? id).toLowerCase();
            return query
              .toLowerCase()
              .trim()
              .split(/\s+/)
              .every((word) => haystack.includes(word))
              ? 1
              : 0;
          }}
        >
          <CommandInput
            placeholder={text.searchRepositories}
            aria-label={text.searchRepositories}
          />
          <CommandList className="max-h-[min(15rem,calc(var(--radix-popover-content-available-height)_-_3rem))]">
            <CommandEmpty>{text.noMatchingRepositories}</CommandEmpty>
            <CommandGroup>
              {repositories.map((repo) => (
                <CommandItem
                  key={repo.id}
                  value={repo.id}
                  keywords={[repo.label]}
                  onSelect={() => {
                    onChange(repo.id);
                    setOpen(false);
                  }}
                >
                  <GitBranchIcon
                    aria-hidden="true"
                    className="text-muted-foreground"
                  />
                  <span className="min-w-0 flex-1 truncate">{repo.label}</span>
                  {repo.id === value && (
                    <>
                      <CheckIcon aria-hidden="true" className="ml-auto" />
                      <span className="sr-only">{text.currentRepository}</span>
                    </>
                  )}
                </CommandItem>
              ))}
            </CommandGroup>
          </CommandList>
        </Command>
      </PopoverContent>
    </Popover>
  );
}
