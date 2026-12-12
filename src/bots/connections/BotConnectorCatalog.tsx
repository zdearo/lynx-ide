import { useEffect, useRef, useState } from "react";
import { CaretRightIcon, MagnifyingGlassIcon } from "@phosphor-icons/react";

import type { ConnectionKind } from "@/bindings";
import { BotConnectorMark } from "@/bots/connections/BotConnectorMark";
import {
  findConnections,
  findReceivers,
  type AppProvider,
} from "@/bots/connections/bot-catalog-model";
import {
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { botCatalog as text } from "@/ui-copy/bot-catalog";

const choiceStyles =
  "w-full min-w-0 rounded-lg border border-sidebar-border bg-card/50 text-left transition-colors hover:border-ring/40 hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring";

export function BotConnectorCatalog({
  onSelect,
  onWebhook,
}: {
  onWebhook: (kind: ConnectionKind) => void;
  onSelect: (value: AppProvider) => void;
}) {
  const [query, setQuery] = useState("");
  const search = useRef<HTMLInputElement>(null);
  useEffect(() => search.current?.focus(), []);
  const receivers = findReceivers(query);
  const matches = findConnections(query);
  const apps = matches.filter((value) => value !== "webhook");

  return (
    <>
      <DialogHeader className="pr-6">
        <DialogTitle className="text-base">{text.title}</DialogTitle>
        <DialogDescription>{text.description}</DialogDescription>
      </DialogHeader>
      <div className="grid min-w-0 gap-5" data-bot-connector-catalog>
        <div className="relative">
          <MagnifyingGlassIcon
            aria-hidden="true"
            className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            ref={search}
            aria-label={text.search}
            placeholder={text.search}
            type="search"
            autoComplete="off"
            value={query}
            className="h-9 pl-9"
            onChange={(event) => setQuery(event.target.value)}
          />
        </div>
        {apps.length > 0 && (
          <section aria-label={text.apps} className="grid gap-2">
            <h3 className="text-meta font-medium text-muted-foreground">
              {text.apps}
            </h3>
            <ul
              data-bot-catalog-apps
              className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,10rem),1fr))] gap-3"
            >
              {apps.map((entry) => {
                const { label, summary } = text.providers[entry];
                return (
                  <li key={entry} className="min-w-0">
                    <button
                      type="button"
                      className={`${choiceStyles} flex h-full min-h-30 flex-col items-start gap-3 p-3.5`}
                      onClick={() => onSelect(entry)}
                    >
                      <span className="flex w-full items-start justify-between gap-1">
                        <span className="flex size-10 shrink-0 items-center justify-center rounded-md border border-sidebar-border bg-background">
                          <BotConnectorMark entry={entry} className="size-6" />
                        </span>
                        <CaretRightIcon
                          aria-hidden="true"
                          className="mt-0.5 size-3.5 shrink-0 text-muted-foreground"
                        />
                      </span>
                      <span className="grid min-w-0 gap-1">
                        <span className="text-ui font-medium">{label}</span>
                        <span className="text-meta leading-snug text-muted-foreground">
                          {summary}
                        </span>
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </section>
        )}
        {receivers.length > 0 && (
          <section aria-label={text.events} className="grid gap-2">
            <h3 className="text-meta font-medium text-muted-foreground">
              {text.events}
            </h3>
            <ul className="grid gap-1.5">
              {receivers.map((kind) => {
                const custom = kind === "generic";
                const entry = custom
                  ? text.providers.webhook
                  : text.receivers[kind];
                return (
                  <li key={kind} className="min-w-0">
                    <button
                      type="button"
                      className={`${choiceStyles} flex items-center gap-3 p-3`}
                      onClick={() => onWebhook(kind)}
                    >
                      <span className="flex size-9 shrink-0 items-center justify-center rounded-md border border-sidebar-border bg-background">
                        <BotConnectorMark
                          entry={custom ? "webhook" : "github"}
                          className="size-5"
                        />
                      </span>
                      <span className="grid min-w-0 flex-1 gap-0.5">
                        <span className="text-ui font-medium">
                          {entry.label}
                        </span>
                        <span className="text-meta text-muted-foreground">
                          {entry.summary}
                        </span>
                      </span>
                      <CaretRightIcon
                        aria-hidden="true"
                        className="size-3.5 shrink-0 text-muted-foreground"
                      />
                    </button>
                  </li>
                );
              })}
            </ul>
          </section>
        )}
        {!apps.length && !receivers.length && (
          <p role="status" className="py-3 text-nested text-muted-foreground">
            {text.noResults}
          </p>
        )}
      </div>
    </>
  );
}
