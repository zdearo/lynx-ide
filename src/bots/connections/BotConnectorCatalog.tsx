import { useEffect, useRef, useState } from "react";
import { CaretRightIcon, MagnifyingGlassIcon } from "@phosphor-icons/react";

import { catalogIcons } from "@/bots/connections/bot-catalog-icons";
import {
  findConnections,
  type CatalogEntry,
} from "@/bots/connections/bot-catalog-model";
import {
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { botCatalog as text } from "@/ui-copy/bot-catalog";

export function BotConnectorCatalog({
  onSelect,
}: {
  onSelect: (value: CatalogEntry) => void;
}) {
  const [query, setQuery] = useState("");
  const search = useRef<HTMLInputElement>(null);
  useEffect(() => search.current?.focus(), []);
  const matches = findConnections(query);
  const apps = matches.filter((value) => value !== "webhook");

  function row(value: CatalogEntry) {
    const { label, summary } = text.providers[value];
    const Icon = catalogIcons[value];
    return (
      <li key={value} className="min-w-0">
        <button
          type="button"
          className="flex w-full min-w-0 items-center gap-2.5 rounded-md px-2.5 py-2.5 text-left hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
          onClick={() => onSelect(value)}
        >
          <span className="flex size-8 shrink-0 items-center justify-center rounded-md border border-sidebar-border bg-background/50">
            <Icon aria-hidden="true" className="size-4" />
          </span>
          <span className="grid min-w-0 flex-1 gap-0.5">
            <span className="text-ui font-medium">{label}</span>
            <span className="text-meta text-muted-foreground">{summary}</span>
          </span>
          <CaretRightIcon
            aria-hidden="true"
            className="size-3 shrink-0 text-muted-foreground"
          />
        </button>
      </li>
    );
  }

  return (
    <>
      <DialogHeader>
        <DialogTitle>{text.title}</DialogTitle>
        <DialogDescription>{text.description}</DialogDescription>
      </DialogHeader>
      <div className="grid min-w-0 gap-3" data-bot-connector-catalog>
        <div className="relative">
          <MagnifyingGlassIcon
            aria-hidden="true"
            className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            ref={search}
            aria-label={text.search}
            placeholder={text.search}
            type="search"
            autoComplete="off"
            value={query}
            className="pl-8"
            onChange={(event) => setQuery(event.target.value)}
          />
        </div>
        {apps.length > 0 && (
          <section aria-label={text.apps} className="grid gap-1">
            <h3 className="px-1 text-meta font-medium text-muted-foreground">
              {text.apps}
            </h3>
            <ul className="divide-y divide-sidebar-border rounded-md border border-sidebar-border bg-card/50">
              {apps.map(row)}
            </ul>
          </section>
        )}
        {matches.includes("webhook") && (
          <section aria-label={text.events} className="grid gap-1">
            <h3 className="px-1 text-meta font-medium text-muted-foreground">
              {text.events}
            </h3>
            <ul className="rounded-md border border-sidebar-border bg-card/50">
              {row("webhook")}
            </ul>
          </section>
        )}
        {matches.length === 0 && (
          <p
            role="status"
            className="px-2 py-3 text-nested text-muted-foreground"
          >
            {text.noResults}
          </p>
        )}
      </div>
    </>
  );
}
