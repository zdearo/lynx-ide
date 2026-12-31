import { useEffect, useState } from "react";
import {
  CaretDownIcon,
  CaretLeftIcon,
  CaretRightIcon,
  CheckIcon,
} from "@phosphor-icons/react";

import type { ChatAgent, ModelOption } from "@/bindings";
import { SegmentedControl } from "@/components/SegmentedControl";
import { Button } from "@/components/ui/button";
import {
  Command,
  CommandEmpty,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

import { familyOf, groupBy, providerOf, resolveChoice } from "./chat-models";
import { modelsKey, useChatStore } from "./chat-store";

/** The composer's picks: nothing drawn until they are pointed at. */
export const QUIET_TRIGGER =
  "bg-transparent text-muted-foreground hover:text-foreground focus-visible:ring-0 focus-visible:bg-muted dark:bg-transparent dark:hover:bg-muted";

const effortName = (effort: string) =>
  effort === "xhigh"
    ? copy.chat.extraHigh
    : effort.charAt(0).toUpperCase() + effort.slice(1);

const providerName = (id: string) =>
  id
    .split("-")
    .map((word) => word.charAt(0).toUpperCase() + word.slice(1))
    .join(" ")
    .replace("Opencode", "OpenCode");

/**
 * The model and how hard it thinks, picked in one place. With providers the first step is the
 * provider; without them it is the model's line, and then its version.
 */
export function ModelPicker({
  chat,
  agent,
  worktree,
}: {
  chat: string;
  agent: ChatAgent;
  worktree: string;
}) {
  const [open, setOpen] = useState(false);
  /** The provider or line whose models are listed; `null` is the first step. */
  const [group, setGroup] = useState<string | null>(null);
  const models = useChatStore(
    (state) => state.models[modelsKey(agent, worktree)],
  );
  const wanted = useChatStore(
    (state) => state.choices[chat] ?? state.last[agent],
  );
  useEffect(() => {
    void useChatStore.getState().loadModels(agent, worktree);
  }, [agent, worktree]);

  const choice = resolveChoice(models ?? [], wanted);
  const picked = models?.find((model) => model.id === choice.model);
  const efforts = picked?.efforts ?? [];
  const name =
    picked?.name ?? (models ? copy.chat.noModelList : copy.chat.loadingModels);
  const effort = choice.effort ? effortName(choice.effort) : null;

  const byProvider = (models ?? []).some((model) => providerOf(model.id));
  const groupOf = (model: ModelOption) =>
    byProvider ? providerOf(model.id) : familyOf(model.name);
  const groups = groupBy(models ?? [], groupOf);
  const groupName = (id: string) => (byProvider ? providerName(id) : id);
  const listed = groups.find(([id]) => id === group)?.[1];

  const pickModel = (model: ModelOption) => {
    useChatStore
      .getState()
      .pick(
        chat,
        resolveChoice([model], { model: model.id, effort: choice.effort }),
      );
    // With an effort to set, the picker stays for it.
    if (model.efforts.length === 0) setOpen(false);
  };
  const row = (model: ModelOption) => (
    <Row
      key={model.id}
      value={model.id}
      name={model.name}
      current={model.id === choice.model}
      onSelect={() => pickModel(model)}
    />
  );

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        // Opens where the current model is.
        const at = picked && groupOf(picked);
        const alone =
          !byProvider && groups.find(([id]) => id === at)?.[1].length === 1;
        if (next) setGroup(at && !alone ? at : null);
        setOpen(next);
      }}
    >
      <PopoverTrigger asChild>
        <Button
          variant="ghost"
          aria-label={copy.chat.modelAndEffort(name, effort)}
          className={cn("min-w-0 font-normal", QUIET_TRIGGER)}
        >
          <span className="truncate text-foreground">{name}</span>
          {effort && <span>{effort}</span>}
          <CaretDownIcon className="text-muted-foreground" />
        </Button>
      </PopoverTrigger>
      <PopoverContent align="start" className="w-96 overflow-hidden">
        {listed && (
          <div className="px-1 pt-1">
            <Button
              variant="ghost"
              className="w-full justify-start"
              onClick={() => setGroup(null)}
            >
              <CaretLeftIcon />
              {groupName(group ?? "")}
            </Button>
          </div>
        )}
        {/* A new step starts with an empty search. */}
        <Command key={group ?? ""} defaultValue={choice.model ?? undefined}>
          <CommandInput
            autoFocus
            placeholder={
              byProvider && !listed
                ? copy.chat.searchProviders
                : copy.chat.searchModels
            }
          />
          <CommandList className="p-1">
            <CommandEmpty>
              {models ? copy.chat.noModels : copy.chat.loadingModels}
            </CommandEmpty>
            {listed
              ? listed.map(row)
              : groups.map(([id, members]) =>
                  // A line with one version is the pick itself.
                  !byProvider && members.length === 1 ? (
                    row(members[0])
                  ) : (
                    <CommandItem
                      key={id}
                      value={id}
                      keywords={[groupName(id)]}
                      onSelect={() => setGroup(id)}
                    >
                      <span className="min-w-0 flex-1 truncate">
                        {groupName(id)}
                      </span>
                      {picked && groupOf(picked) === id && (
                        <CheckIcon aria-label={copy.chat.current} />
                      )}
                      <span className="text-meta text-muted-foreground tabular-nums">
                        {members.length}
                      </span>
                      <CaretRightIcon />
                    </CommandItem>
                  ),
                )}
          </CommandList>
        </Command>
        {/* Outside the list, which keeps Enter and the arrows to itself. */}
        {efforts.length > 0 && (
          <div className="bg-muted/40 p-1">
            <SegmentedControl
              fill
              label={copy.chat.effortLabel}
              value={choice.effort ?? ""}
              options={efforts.map((id) => ({
                value: id,
                label: effortName(id),
              }))}
              onChange={(id) => {
                useChatStore
                  .getState()
                  .pick(chat, { model: choice.model, effort: id });
              }}
            />
          </div>
        )}
      </PopoverContent>
    </Popover>
  );
}

function Row({
  value,
  name,
  current,
  onSelect,
}: {
  value: string;
  name: string;
  current: boolean;
  onSelect: () => void;
}) {
  return (
    // The id too, so a provider's name finds its models.
    <CommandItem value={value} keywords={[name]} onSelect={onSelect}>
      <span className="min-w-0 flex-1 truncate">{name}</span>
      {current && <CheckIcon aria-label={copy.chat.current} />}
    </CommandItem>
  );
}
