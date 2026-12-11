import { useState } from "react";
import { CaretRightIcon, PlusIcon } from "@phosphor-icons/react";

import { ProfileAccountSetup } from "@/bots/connections/BotAccountSetup";
import { BotConnectorMark } from "@/bots/connections/BotConnectorMark";
import {
  appProviders,
  type AppProvider,
} from "@/bots/connections/bot-catalog-model";
import { useBotCatalog } from "@/bots/connections/use-bot-catalog";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { botCatalog as text } from "@/ui-copy/bot-catalog";

export function ConnectionsSettings() {
  const catalog = useBotCatalog(null);
  const [selected, setSelected] = useState<AppProvider>();
  const close = () => setSelected(undefined);
  return (
    <section id="settings-connected-apps" className="grid gap-2">
      <h3 className="text-ui font-semibold">{text.apps}</h3>
      {catalog.initialError && (
        <div className="flex flex-wrap items-center gap-2">
          <p role="alert" className="text-nested text-destructive">
            {text.account.loadError}
          </p>
          <Button
            size="xs"
            variant="outline"
            disabled={catalog.busy}
            onClick={() => void catalog.run({ action: "list" })}
          >
            {text.account.retry}
          </Button>
        </div>
      )}
      <ul className="grid gap-2">
        {appProviders.map((provider) => {
          const descriptor = text.providers[provider];
          const account = catalog.view?.accounts.find(
            (account) => account.provider === provider,
          );
          return (
            <li key={provider} className="min-w-0">
              <Button
                variant="outline"
                disabled={!catalog.view || catalog.busy}
                className="h-auto min-h-14 w-full justify-start gap-3 bg-sidebar p-3 text-left font-normal"
                onClick={() => setSelected(provider)}
              >
                <span className="grid size-8 shrink-0 place-items-center rounded-md border border-sidebar-border bg-card">
                  <BotConnectorMark entry={provider} className="size-4" />
                </span>
                <span className="grid min-w-0 flex-1 gap-0.5">
                  <span className="truncate text-ui font-medium">
                    {descriptor.label}
                  </span>
                  <span className="truncate text-meta text-muted-foreground">
                    {account
                      ? `${account.label} · ${text.account.usedBy(account.usedBy.length)}`
                      : descriptor.summary}
                  </span>
                </span>
                {account ? (
                  <>
                    <span className="text-meta text-muted-foreground">
                      {text.account.connected}
                    </span>
                    <CaretRightIcon className="text-muted-foreground" />
                  </>
                ) : (
                  <>
                    <PlusIcon className="text-muted-foreground" />
                    <span className="sr-only">{text.account.connect}</span>
                  </>
                )}
              </Button>
            </li>
          );
        })}
      </ul>
      <Dialog
        open={!!selected}
        onOpenChange={(open) => !open && !catalog.busy && close()}
      >
        <DialogContent className="max-h-[90dvh] overflow-y-auto sm:max-w-lg">
          {selected && (
            <ProfileAccountSetup
              key={selected}
              provider={selected}
              catalog={catalog}
              onClose={close}
            />
          )}
        </DialogContent>
      </Dialog>
    </section>
  );
}
