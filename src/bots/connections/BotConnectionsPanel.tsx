import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import {
  ArrowClockwiseIcon,
  ArrowLeftIcon,
  ArrowUpRightIcon,
  CaretDownIcon,
  CaretRightIcon,
  CopyIcon,
  DotsThreeIcon,
  GithubLogoIcon,
  PlugsConnectedIcon,
  PlusIcon,
  WebhooksLogoIcon,
} from "@phosphor-icons/react";
import { toast } from "sonner";

import {
  commands,
  type ConnectionAction,
  type ConnectionKind,
  type ConnectionView,
} from "@/bindings";
import { BotAccountSetup } from "@/bots/connections/BotAccountSetup";
import { BotConnectorCatalog } from "@/bots/connections/BotConnectorCatalog";
import { BotConnectorMark } from "@/bots/connections/BotConnectorMark";
import type {
  AppProvider,
  CatalogEntry,
} from "@/bots/connections/bot-catalog-model";
import { useBotCatalog } from "@/bots/connections/use-bot-catalog";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { cn } from "@/lib/utils";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";
import { botCatalog } from "@/ui-copy/bot-catalog";
import { botTriggers } from "@/ui-copy/bot-triggers";

const text = copy.bots.connections;
const githubEvents = botTriggers.githubEvents;
const hint = "text-meta leading-relaxed text-muted-foreground";

function ask(botId: string, request: ConnectionAction) {
  return unwrap(commands.botsConnections(botId, request));
}

function nameOf(item: ConnectionView) {
  if (item.kind === "githubEvents") return githubEvents.name(item.repo);
  return item.localUrl ? text.direct : item.repo || text.generic;
}

function statusOf(item: ConnectionView) {
  return item.enabled ? "active" : item.tested ? "paused" : "needsTest";
}

function ConnectionStatus({ item }: { item: ConnectionView }) {
  const status = statusOf(item);
  return (
    <span className="inline-flex shrink-0 items-center gap-1.5 text-meta text-muted-foreground">
      <span
        aria-hidden="true"
        className={cn(
          "size-1.5 rounded-full",
          status === "active" ? "bg-live" : "border border-muted-foreground",
        )}
      />
      {text.status[status]}
    </span>
  );
}

export function BotConnectionsPanel({ botId }: { botId: string }) {
  return <ConnectionWorkspace key={botId} botId={botId} />;
}

function ConnectionWorkspace({ botId }: { botId: string }) {
  const [connections, setConnections] = useState<ConnectionView[]>();
  const [loadProblem, setLoadProblem] = useState(false);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [kind, setKind] = useState<ConnectionKind | null>(null);
  const [delivery, setDelivery] = useState<"direct" | "relay">("direct");
  const direct = kind === "generic" && delivery === "direct";
  const [catalogOpen, setCatalogOpen] = useState(false);
  const [appProvider, setAppProvider] = useState<AppProvider | null>(null);
  const catalog = useBotCatalog(botId);
  const assigned = catalog.view?.accounts.filter((item) => item.assigned) ?? [];
  const total = (connections?.length ?? 0) + assigned.length;
  const [secret, setSecret] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<"remove" | "rotate">();
  const [selected, setSelected] = useState<string>();
  const [setupOpen, setSetupOpen] = useState(false);
  const title = useRef<HTMLHeadingElement>(null);
  const addButton = useRef<HTMLButtonElement>(null);
  const catalogOpener = useRef<HTMLButtonElement>(null);
  const relayHeader = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (kind) relayHeader.current?.focus();
  }, [kind]);
  const rows = useRef(new Map<string, HTMLButtonElement>());
  const inFlight = useRef(false);
  const refreshEpoch = useRef(0);
  const current = connections?.find((item) => item.id === selected);
  const showSetup = setupOpen || secret !== null;

  useEffect(() => {
    let active = true;
    let running = false;
    async function read() {
      if (running || inFlight.current) return;
      const epoch = refreshEpoch.current;
      running = true;
      try {
        const next = await ask(botId, { action: "list" });
        if (active && epoch === refreshEpoch.current) {
          setConnections(next.connections);
          setLoadProblem(false);
        }
      } catch {
        if (active && epoch === refreshEpoch.current) setLoadProblem(true);
      } finally {
        running = false;
      }
    }
    void read();
    const id = window.setInterval(() => void read(), 5000);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, [botId]);

  function openConnection(id: string) {
    setSelected(id);
    setProblem("");
    setSecret(null);
    setSetupOpen(false);
    setConfirm(undefined);
    requestAnimationFrame(() => title.current?.focus());
  }

  function closeConnection() {
    const previous = selected;
    setSelected(undefined);
    setProblem("");
    setSecret(null);
    setSetupOpen(false);
    setConfirm(undefined);
    requestAnimationFrame(() =>
      (
        (previous ? rows.current.get(previous) : null) ?? addButton.current
      )?.focus(),
    );
  }

  async function run(request: ConnectionAction) {
    if (inFlight.current) return;
    inFlight.current = true;
    refreshEpoch.current += 1;
    setBusy(true);
    setProblem("");
    try {
      const result = await ask(botId, request);
      setConnections(result.connections);
      setLoadProblem(false);
      if (request.action === "create" || request.action === "createDirect") {
        const created = result.connections.filter(
          (item) => !connections?.some((old) => old.id === item.id),
        );
        setKind(null);
        setCatalogOpen(false);
        setAppProvider(null);
        if (created.length !== 1) {
          // A concurrent change can make the row ambiguous. Never show a key beside another URL.
          setProblem(text.newConnectionAmbiguous);
          return;
        }
        openConnection(created[0].id);
      }
      if (request.action === "remove") closeConnection();
      if (result.signingSecret) {
        setSetupOpen(true);
        setSecret(result.signingSecret);
      }
      setConfirm(undefined);
    } catch (error) {
      setProblem(error instanceof Error ? error.message : text.updateError);
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }

  function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!kind) return;
    const values = new FormData(event.currentTarget);
    if (direct) {
      void run({
        action: "createDirect",
        publicOrigin: String(values.get("publicOrigin") ?? "").trim(),
      });
      return;
    }
    void run({
      action: "create",
      relay: String(values.get("relay") ?? "").trim(),
      token: String(values.get("token") ?? "").trim(),
      kind,
      repo: String(values.get("repo") ?? "").trim(),
    });
  }

  function openForm(value: ConnectionKind) {
    setKind(value);
    setProblem("");
  }

  function closeForm() {
    setKind(null);
    setCatalogOpen(false);
    setAppProvider(null);
    setProblem("");
  }

  function chooseCatalogEntry(value: CatalogEntry) {
    setCatalogOpen(true);
    setProblem("");
    catalog.clearProblem();
    setAppProvider(value === "webhook" ? null : value);
    setKind(value === "webhook" ? "generic" : null);
    setDelivery("direct");
  }

  return (
    <section
      aria-label={text.title}
      className="h-full min-h-0 min-w-0 overflow-auto"
      data-bot-connections
    >
      {!current ? (
        <div className="grid min-w-0 gap-3 p-3">
          <div className="flex min-w-0 items-center justify-between gap-2">
            <h3 className="truncate text-ui font-medium">
              {text.list}
              {!!total && (
                <span className="ml-2 text-meta tabular-nums text-muted-foreground">
                  {total}
                </span>
              )}
            </h3>
            <Button
              ref={addButton}
              size="xs"
              variant="outline"
              disabled={busy}
              onClick={(event) => {
                catalogOpener.current = event.currentTarget;
                setCatalogOpen(true);
                setAppProvider(null);
                setKind(null);
                setProblem("");
                catalog.clearProblem();
              }}
            >
              <PlusIcon /> {text.create}
            </Button>
          </div>
          {(loadProblem || (!kind && problem)) && (
            <p role="alert" className="text-meta text-destructive">
              {(!kind && problem) || text.listError}
            </p>
          )}
          {catalog.initialError && (
            <div className="flex flex-wrap items-center justify-between gap-1.5">
              <p role="alert" className="text-meta text-destructive">
                {botCatalog.account.loadError}
              </p>
              <Button
                size="xs"
                variant="outline"
                disabled={catalog.busy}
                onClick={() => void catalog.run({ action: "list" })}
              >
                {botCatalog.account.retry}
              </Button>
            </div>
          )}
          {assigned.length > 0 && (
            <div className="grid min-w-0 gap-1.5">
              <h4 className={hint}>{botCatalog.current}</h4>
              <ul
                aria-label={botCatalog.current}
                className="min-w-0 divide-y divide-sidebar-border rounded-md border border-sidebar-border bg-card/50"
              >
                {assigned.map((account) => {
                  const label = botCatalog.providers[account.provider].label;
                  return (
                    <li key={account.id}>
                      <button
                        type="button"
                        className="flex w-full min-w-0 items-center gap-2 rounded-md p-2.5 text-left hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
                        onClick={(event) => {
                          catalogOpener.current = event.currentTarget;
                          chooseCatalogEntry(account.provider);
                        }}
                      >
                        <BotConnectorMark
                          entry={account.provider}
                          className="size-4 shrink-0"
                        />
                        <span className="grid min-w-0 flex-1 gap-0.5">
                          <span className="truncate text-nested font-medium">
                            {label}
                          </span>
                          <span className="truncate text-meta text-muted-foreground">
                            {account.repository || account.label}
                          </span>
                        </span>
                        <span className="shrink-0 text-meta text-muted-foreground">
                          {botCatalog.account.connected}
                        </span>
                        <CaretRightIcon
                          aria-hidden="true"
                          className="size-3 shrink-0 text-muted-foreground"
                        />
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          )}
          {!connections ? (
            !loadProblem && (
              <p role="status" className={hint}>
                {text.loading}
              </p>
            )
          ) : connections.length === 0 ? (
            assigned.length === 0 && (
              <div className="grid justify-items-center gap-1.5 rounded-lg border border-dashed border-sidebar-border px-3 py-7 text-center">
                <PlugsConnectedIcon
                  aria-hidden="true"
                  className="mb-1 size-5 text-muted-foreground"
                />
                <p className="text-ui font-medium">{text.empty}</p>
                <p className={hint}>{botCatalog.mixed}</p>
              </div>
            )
          ) : (
            <ul
              aria-label={text.list}
              className="min-w-0 divide-y divide-sidebar-border rounded-md border border-sidebar-border bg-card/50"
            >
              {connections.map((item) => {
                const Icon =
                  item.kind !== "generic" ? GithubLogoIcon : WebhooksLogoIcon;
                return (
                  <li key={item.id} className="min-w-0">
                    <button
                      ref={(element) => {
                        if (element) rows.current.set(item.id, element);
                        else rows.current.delete(item.id);
                      }}
                      type="button"
                      className="flex w-full min-w-0 items-center gap-2 rounded-md p-2.5 text-left hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
                      onClick={() => openConnection(item.id)}
                    >
                      <Icon
                        aria-hidden="true"
                        className="size-4 shrink-0 text-muted-foreground"
                      />
                      <span
                        className="min-w-0 flex-1 truncate text-nested font-medium"
                        title={nameOf(item)}
                      >
                        {nameOf(item)}
                      </span>
                      <ConnectionStatus item={item} />
                      <CaretRightIcon
                        aria-hidden="true"
                        className="size-3 shrink-0 text-muted-foreground"
                      />
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      ) : (
        <div data-bot-connection-setup>
          <header className="flex min-w-0 items-center gap-2 border-b border-sidebar-border p-2.5">
            <TooltipIconButton
              label={text.back}
              disabled={busy}
              onClick={closeConnection}
            >
              <ArrowLeftIcon />
            </TooltipIconButton>
            <div className="min-w-0 flex-1">
              <h3
                ref={title}
                tabIndex={-1}
                className="truncate text-ui font-semibold outline-none"
              >
                {nameOf(current)}
              </h3>
              <ConnectionStatus item={current} />
            </div>
            <DropdownMenu modal={false}>
              <DropdownMenuTrigger asChild>
                <TooltipIconButton label={text.manage} disabled={busy}>
                  <DotsThreeIcon />
                </TooltipIconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" className="w-auto min-w-44">
                <DropdownMenuItem onSelect={() => setConfirm("rotate")}>
                  {text.rotate}
                </DropdownMenuItem>
                <DropdownMenuItem
                  variant="destructive"
                  onSelect={() => setConfirm("remove")}
                >
                  {text.remove}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </header>
          <div className="grid min-w-0 gap-4 p-3">
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-sidebar-border bg-card/50 p-2.5">
              <p className={hint}>
                {current.enabled
                  ? text.activeHint
                  : current.tested
                    ? text.pausedHint
                    : current.localUrl
                      ? text.directUntestedHint
                      : text.untestedHint}
              </p>
              {current.tested ? (
                <Button
                  size="xs"
                  variant={current.enabled ? "outline" : "default"}
                  disabled={busy}
                  onClick={() =>
                    void run({
                      action: "setEnabled",
                      id: current.id,
                      enabled: !current.enabled,
                    })
                  }
                >
                  {current.enabled ? text.pause : text.enable}
                </Button>
              ) : (
                <Button
                  size="xs"
                  disabled={busy}
                  onClick={() => void run({ action: "test", id: current.id })}
                >
                  {text.test}
                </Button>
              )}
            </div>
            {(problem || loadProblem) && (
              <p role="alert" className="text-meta text-destructive">
                {problem || text.listError}
              </p>
            )}
            <section className="min-w-0 rounded-md border border-sidebar-border">
              <button
                type="button"
                aria-expanded={showSetup}
                className="flex w-full min-w-0 items-center gap-2 rounded-md px-2.5 py-2 text-left text-nested font-medium hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
                onClick={() => {
                  setSetupOpen(!showSetup);
                  if (showSetup) setSecret(null);
                }}
              >
                {showSetup ? (
                  <CaretDownIcon aria-hidden="true" className="size-3" />
                ) : (
                  <CaretRightIcon aria-hidden="true" className="size-3" />
                )}
                {text.setup}
              </button>
              {showSetup && (
                <div className="grid min-w-0 gap-2.5 border-t border-sidebar-border p-2.5">
                  <p className={hint}>
                    {current.kind === "githubEvents"
                      ? githubEvents.setup
                      : current.kind === "github"
                        ? text.githubSetup
                        : current.localUrl
                          ? text.directSetup
                          : text.genericSetup}
                  </p>
                  <SecretCopy
                    label={current.localUrl ? text.localUrl : text.url}
                    copyLabel={
                      current.localUrl ? text.copyLocalUrl : text.copyUrl
                    }
                    value={current.localUrl ?? current.url}
                  />
                  {current.localUrl && current.localUrl !== current.url && (
                    <SecretCopy
                      label={text.publicUrl}
                      copyLabel={text.copyPublicUrl}
                      value={current.url}
                    />
                  )}
                  {current.localUrl && (
                    <p className={hint}>{text.genericSetup}</p>
                  )}
                  {secret && (
                    <div className="grid min-w-0 gap-1.5">
                      <SecretCopy
                        label={text.secret}
                        copyLabel={text.copySecret}
                        value={secret}
                        privateValue
                      />
                      <p className={hint}>{text.secretHint}</p>
                      <Button
                        size="xs"
                        variant="ghost"
                        className="w-fit"
                        onClick={() => setSecret(null)}
                      >
                        {text.hide}
                      </Button>
                    </div>
                  )}
                  <div className="flex flex-wrap gap-1">
                    {current.kind !== "generic" && (
                      <GitHubLink repo={current.repo} page="settings" />
                    )}
                    {current.tested && (
                      <Button
                        size="xs"
                        variant="outline"
                        disabled={busy}
                        onClick={() =>
                          void run({ action: "test", id: current.id })
                        }
                      >
                        {text.test}
                      </Button>
                    )}
                  </div>
                </div>
              )}
            </section>
            <section className="min-w-0">
              <div className="mb-1 flex items-center justify-between gap-2">
                <h4 className="text-nested font-medium">{text.deliveries}</h4>
                <TooltipIconButton
                  label={text.refresh}
                  disabled={busy}
                  onClick={() =>
                    void run({ action: "refresh", id: current.id })
                  }
                >
                  <ArrowClockwiseIcon />
                </TooltipIconButton>
              </div>
              {current.recent.length > 0 ? (
                <DeliveryList view={current} />
              ) : (
                <p className={hint}>{text.noDeliveries}</p>
              )}
            </section>
          </div>
        </div>
      )}
      <Dialog
        open={catalogOpen || kind !== null}
        onOpenChange={(open) => !open && !busy && closeForm()}
      >
        <DialogContent
          data-bot-connection-form={kind ? "" : undefined}
          className={cn(
            "max-h-[90dvh] overflow-y-auto",
            !kind && !appProvider && "gap-5 sm:max-w-2xl sm:p-6",
          )}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            if (selected) title.current?.focus();
            else if (catalogOpener.current?.isConnected)
              catalogOpener.current.focus();
            else addButton.current?.focus();
          }}
        >
          {kind ? (
            <>
              <DialogHeader>
                <DialogTitle
                  ref={relayHeader}
                  tabIndex={-1}
                  className="outline-none"
                >
                  {kind === "githubEvents"
                    ? githubEvents.create
                    : kind === "github"
                      ? text.addGitHub
                      : text.addWebhook}
                </DialogTitle>
                <DialogDescription>
                  {kind === "githubEvents"
                    ? githubEvents.hint
                    : kind === "github"
                      ? text.githubHint
                      : direct
                        ? text.directHint
                        : text.genericHint}
                </DialogDescription>
              </DialogHeader>
              <form className="grid min-w-0 gap-3" onSubmit={create}>
                {kind !== "generic" && (
                  <label className="grid gap-1 text-nested">
                    {text.repo}
                    <Input
                      name="repo"
                      autoComplete="off"
                      spellCheck={false}
                      placeholder={text.repoPlaceholder}
                      required
                    />
                  </label>
                )}
                {kind === "generic" && (
                  <div className="grid gap-1">
                    <label htmlFor="webhook-delivery" className="text-nested">
                      {text.webhookDelivery}
                    </label>
                    <Select
                      value={delivery}
                      onValueChange={(value) => {
                        setDelivery(value === "relay" ? "relay" : "direct");
                        setProblem("");
                      }}
                    >
                      <SelectTrigger id="webhook-delivery" className="w-full">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="direct">{text.direct}</SelectItem>
                        <SelectItem value="relay">
                          {text.existingRelay}
                        </SelectItem>
                      </SelectContent>
                    </Select>
                  </div>
                )}
                {direct ? (
                  <label className="grid gap-1 text-nested">
                    {text.publicOrigin}
                    <Input
                      name="publicOrigin"
                      type="url"
                      autoComplete="off"
                      spellCheck={false}
                      placeholder={text.publicOriginPlaceholder}
                    />
                    <span className={hint}>{text.publicOriginHint}</span>
                  </label>
                ) : (
                  <>
                    <label className="grid gap-1 text-nested">
                      {text.relay}
                      <Input
                        name="relay"
                        type="url"
                        autoComplete="off"
                        placeholder={text.relayPlaceholder}
                        required
                      />
                    </label>
                    <label className="grid gap-1 text-nested">
                      {text.token}
                      <Input
                        name="token"
                        type="password"
                        autoComplete="off"
                        required
                        minLength={64}
                        maxLength={64}
                      />
                      <span className={hint}>{text.tokenHint}</span>
                    </label>
                  </>
                )}
                {problem && (
                  <p role="alert" className="text-meta text-destructive">
                    {problem}
                  </p>
                )}
                <DialogFooter className="mt-1">
                  <Button
                    type="button"
                    variant="outline"
                    disabled={busy}
                    onClick={closeForm}
                  >
                    {text.cancel}
                  </Button>
                  <Button type="submit" disabled={busy}>
                    {text.createPaused}
                  </Button>
                </DialogFooter>
              </form>
            </>
          ) : appProvider ? (
            <BotAccountSetup
              key={appProvider}
              provider={appProvider}
              catalog={catalog}
              onBack={() => {
                setAppProvider(null);
                catalog.clearProblem();
              }}
              onClose={closeForm}
              onGithubRelay={() => openForm("github")}
              onGithubEvents={() => openForm("githubEvents")}
            />
          ) : (
            <BotConnectorCatalog onSelect={chooseCatalogEntry} />
          )}
        </DialogContent>
      </Dialog>
      {current && confirm && (
        <Dialog
          open
          onOpenChange={(open) => !open && !busy && setConfirm(undefined)}
        >
          <DialogContent>
            <DialogHeader>
              <DialogTitle>
                {confirm === "rotate" ? text.confirmRotate : text.confirmRemove}
              </DialogTitle>
              <DialogDescription>
                {confirm === "rotate"
                  ? text.rotateHint
                  : current?.localUrl
                    ? text.directRemoveHint
                    : text.removeHint}
              </DialogDescription>
            </DialogHeader>
            {problem && (
              <p role="alert" className="text-meta text-destructive">
                {problem}
              </p>
            )}
            <DialogFooter>
              <Button
                variant="outline"
                disabled={busy}
                onClick={() => setConfirm(undefined)}
              >
                {text.cancel}
              </Button>
              <Button
                variant="destructive"
                disabled={busy}
                onClick={() => void run({ action: confirm, id: current.id })}
              >
                {confirm === "rotate" ? text.rotate : text.remove}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}
    </section>
  );
}

function SecretCopy({
  label,
  copyLabel,
  value,
  privateValue,
}: {
  label: string;
  copyLabel: string;
  value: string;
  privateValue?: boolean;
}) {
  const field = useId();
  async function copyValue() {
    try {
      await navigator.clipboard.writeText(value);
      toast.success(text.copied);
    } catch {
      toast.error(text.copyFailed);
    }
  }
  return (
    <div className="grid min-w-0 gap-1 text-meta">
      <label htmlFor={field}>{label}</label>
      <span className="flex min-w-0 items-center gap-1">
        <Input
          id={field}
          type={privateValue ? "password" : "text"}
          name={privateValue ? "webhook-secret" : "webhook-url"}
          value={value}
          onFocus={(event) => event.currentTarget.select()}
          readOnly
          className="min-w-0 font-mono"
        />
        <TooltipIconButton
          label={copyLabel}
          size="icon-sm"
          onClick={() => void copyValue()}
        >
          <CopyIcon />
        </TooltipIconButton>
      </span>
    </div>
  );
}

function GitHubLink({ repo, page }: { repo: string; page: string }) {
  const [owner, project] = repo.split("/");
  if (!owner || !project) return null;
  const path =
    page === "settings"
      ? "settings/hooks"
      : `actions/runs/${encodeURIComponent(page)}`;
  const url = `https://github.com/${encodeURIComponent(owner)}/${encodeURIComponent(project)}/${path}`;
  return (
    <Button
      size="xs"
      variant="ghost"
      className="w-fit max-w-full"
      onClick={() =>
        void unwrap(commands.openLink(url)).catch(() =>
          toast.error(text.githubOpenFailed),
        )
      }
    >
      <span className="truncate">
        {page === "settings" ? text.openGitHub : text.openRun}
      </span>
      <ArrowUpRightIcon />
    </Button>
  );
}

function DeliveryList({
  view,
  notifyOnly,
}: {
  view: ConnectionView;
  notifyOnly?: boolean;
}) {
  const deliveries = notifyOnly
    ? view.recent.filter((delivery) => delivery.kind === "received").slice(0, 4)
    : view.recent;
  return (
    <ul
      className="divide-y divide-sidebar-border"
      aria-label={view.repo || text.webhookDeliveries}
    >
      {deliveries.map((delivery) => (
        <li key={delivery.id} className="grid min-w-0 gap-0.5 py-1.5">
          <span className="break-words text-nested">
            {delivery.kind === "test"
              ? text.testReceived
              : view.kind === "github"
                ? text.workflowFailed
                : view.kind === "githubEvents"
                  ? githubEvents.delivery
                  : text.webhookReceived}
            {notifyOnly && view.repo ? ` · ${view.repo}` : ""}
          </span>
          <span className={hint}>
            {delivery.kind !== "test" && delivery.runId
              ? `${text.run(delivery.runId)} · `
              : ""}
            {new Date(delivery.at * 1000).toLocaleString()}
          </span>
          {delivery.kind === "received" &&
            view.kind === "github" &&
            delivery.runId && (
              <GitHubLink repo={view.repo} page={delivery.runId} />
            )}
        </li>
      ))}
    </ul>
  );
}

/** Read-only output of the connector's approved action, also reachable without opening setup. */
export function BotConnectionActivity({ botId }: { botId: string }) {
  const [receipts, setReceipts] = useState<ConnectionView[]>([]);
  useEffect(() => {
    let active = true;
    async function fetchNotices() {
      try {
        const next = await ask(botId, { action: "list" });
        if (active)
          setReceipts(
            next.connections.filter((view) =>
              view.recent.some((item) => item.kind === "received"),
            ),
          );
      } catch {
        // Lack of an available receiver is not a work or conversation error.
      }
    }
    void fetchNotices();
    const id = window.setInterval(() => void fetchNotices(), 5000);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, [botId]);
  if (!receipts.length) return null;
  return (
    <section
      className="border-b border-sidebar-border p-3"
      aria-label={text.activity}
      data-bot-connection-activity
    >
      <h3 className="text-nested font-semibold">{text.activity}</h3>
      {receipts.map((view) => (
        <DeliveryList view={view} key={view.id} notifyOnly />
      ))}
    </section>
  );
}
