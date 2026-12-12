import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  ArrowClockwiseIcon,
  ArrowLeftIcon,
  CaretDownIcon,
  CaretRightIcon,
  DotsThreeIcon,
  GithubLogoIcon,
  PlugsConnectedIcon,
  PlusIcon,
  WebhooksLogoIcon,
} from "@phosphor-icons/react";

import {
  commands,
  type ConnectionAction,
  type ConnectionKind,
  type ConnectionView,
} from "@/bindings";
import { BotAccountSetup } from "@/bots/connections/BotAccountSetup";
import { BotConnectorCatalog } from "@/bots/connections/BotConnectorCatalog";
import { BotConnectorMark } from "@/bots/connections/BotConnectorMark";
import { DeliveryList } from "@/bots/connections/DeliveryList";
import { GitHubRepositoryPicker } from "@/bots/connections/GitHubRepositoryPicker";
import { GitHubLink } from "@/bots/connections/GitHubLink";
import {
  loadPublicOrigin,
  normalizePublicOrigin,
  publicCopyUrl,
  savePublicOrigin,
} from "@/bots/connections/public-origin";
import { SecretCopy } from "@/bots/connections/SecretCopy";
import {
  setBotConnections,
  useBotConnections,
} from "@/bots/connections/bot-connections-store";
import type { AppProvider } from "@/bots/connections/bot-catalog-model";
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

function isLegacy(item: ConnectionView) {
  return item.needsReconfiguration || !item.localUrl;
}

function nameOf(item: ConnectionView) {
  if (item.kind === "githubEvents") return githubEvents.name(item.repo);
  if (item.kind === "github") return item.repo || text.github;
  return item.localUrl ? text.direct : item.repo || text.generic;
}

function statusOf(item: ConnectionView) {
  if (isLegacy(item)) return "needsReconfiguration";
  return item.enabled ? "active" : item.tested ? "paused" : "needsTest";
}

function connectionHint(item: ConnectionView) {
  if (item.needsRepositoryAccess) return text.repositoryAccessMissingHint;
  if (isLegacy(item)) return text.legacyHint;
  if (item.shared) return item.enabled ? text.sharedHint : text.sharedPaused;
  if (item.enabled) return text.activeHint;
  if (!item.tested) return text.untestedHint;
  return item.recent.some((entry) => entry.kind === "received")
    ? text.pausedHint
    : text.verifiedHint;
}

function ConnectionStatus({ item }: { item: ConnectionView }) {
  const status = statusOf(item);
  return (
    <span className="inline-flex shrink-0 items-center gap-1.5 text-meta text-muted-foreground">
      <span
        aria-hidden="true"
        className={cn(
          "size-1.5 rounded-full",
          status === "active" && !item.needsRepositoryAccess && !isLegacy(item)
            ? "bg-live"
            : "border border-muted-foreground",
        )}
      />
      {item.needsRepositoryAccess
        ? text.repositoryAccessMissing
        : text.status[status]}
    </span>
  );
}

type PanelProps = {
  botId: string;
  onTriggers: (button: HTMLButtonElement) => void;
};
export function BotConnectionsPanel(props: PanelProps) {
  return <ConnectionWorkspace key={props.botId} {...props} />;
}

function ConnectionWorkspace({ botId, onTriggers }: PanelProps) {
  const { connections, unavailable: loadProblem } = useBotConnections(botId);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [kind, setKind] = useState<ConnectionKind | null>(null);
  const [repo, setRepo] = useState("");
  const [reusable, setReusable] = useState<{
    repo: string;
    rows: ConnectionView[];
  }>();
  const [lookupBusy, setLookupBusy] = useState(false);
  const [newWebhook, setNewWebhook] = useState(false);
  const lookup = useRef(0);
  const [catalogOpen, setCatalogOpen] = useState(false);
  const [appProvider, setAppProvider] = useState<AppProvider | null>(null);
  const catalog = useBotCatalog(botId);
  const assigned = catalog.view?.accounts.filter((item) => item.assigned) ?? [];
  const githubGrants =
    assigned.find((item) => item.provider === "github")?.grants ?? [];
  const currentReusable = reusable?.repo === repo ? reusable?.rows : undefined;
  const showCreateSetup =
    kind !== "githubEvents" ||
    (!!currentReusable && (!currentReusable.length || newWebhook));
  const total = (connections?.length ?? 0) + assigned.length;
  const [publicOrigin, setPublicOrigin] = useState(loadPublicOrigin);
  const [originDraft, setOriginDraft] = useState(publicOrigin);
  const [secret, setSecret] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<"remove" | "rotate">();
  const [selected, setSelected] = useState<string>();
  const [setupOpen, setSetupOpen] = useState(false);
  const title = useRef<HTMLHeadingElement>(null);
  const addButton = useRef<HTMLButtonElement>(null);
  const catalogOpener = useRef<HTMLButtonElement>(null);
  const formHeader = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (kind) formHeader.current?.focus();
  }, [kind]);
  const rows = useRef(new Map<string, HTMLButtonElement>());
  const inFlight = useRef(false);
  const current = connections?.find((item) => item.id === selected);
  const currentCopyUrl = current?.localUrl
    ? publicCopyUrl(publicOrigin, current.localUrl, current.url)
    : undefined;
  const showSetup = setupOpen || secret !== null;

  function openConnection(id: string) {
    setOriginDraft(publicOrigin);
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
    setBusy(true);
    setProblem("");
    try {
      const result = await ask(botId, request);
      setBotConnections(botId, result.connections);
      if (
        request.action === "create" ||
        request.action === "attachGitHubEvents"
      ) {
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
    if (
      kind === "githubEvents" &&
      (!githubGrants.some((grant) => grant.id === repo) || !showCreateSetup)
    )
      return;
    const origin = normalizePublicOrigin(
      String(values.get("publicOrigin") ?? ""),
    );
    if (origin === null) {
      setProblem(text.publicOriginInvalid);
      return;
    }
    if (origin) {
      setPublicOrigin(origin);
      savePublicOrigin(origin);
    }
    void run({
      action: "create",
      kind,
      repo: kind === "github" ? String(values.get("repo") ?? "").trim() : "",
      repositoryId: kind === "githubEvents" ? repo : "",
      publicOrigin: origin,
    });
  }

  function saveOrigin() {
    const origin = normalizePublicOrigin(originDraft);
    if (origin === null) {
      setProblem(text.publicOriginInvalid);
      return;
    }
    setPublicOrigin(origin);
    savePublicOrigin(origin);
    setProblem("");
  }

  function openForm(value: ConnectionKind) {
    setOriginDraft(publicOrigin);
    setRepo("");
    setNewWebhook(false);
    setReusable(undefined);
    setKind(value);
    setProblem("");
  }

  function closeForm() {
    lookup.current += 1;
    setLookupBusy(false);
    setKind(null);
    setCatalogOpen(false);
    setAppProvider(null);
    setProblem("");
  }

  async function lookupSources(id: string) {
    const attempt = ++lookup.current;
    setRepo(id);
    setNewWebhook(false);
    setReusable(undefined);
    setProblem("");
    setLookupBusy(true);
    try {
      const next = await ask(botId, {
        action: "reusableGitHubEvents",
        repositoryId: id,
      });
      if (lookup.current === attempt)
        setReusable({ repo: id, rows: next.connections });
    } catch {
      if (lookup.current === attempt) setProblem(text.updateError);
    } finally {
      if (lookup.current === attempt) setLookupBusy(false);
    }
  }

  function chooseCatalogEntry(value: AppProvider) {
    setCatalogOpen(true);
    setProblem("");
    catalog.clearProblem();
    setAppProvider(value);
    setKind(null);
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
                            {account.grants.length > 1
                              ? botCatalog.account.repoCount(
                                  account.grants.length,
                                )
                              : account.repository || account.label}
                          </span>
                        </span>
                        <span className="shrink-0 text-meta text-muted-foreground">
                          {botCatalog.account.granted}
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
            <section className="grid min-w-0 gap-1.5">
              <h4 className={hint}>{text.incoming}</h4>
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
                          className="grid min-w-0 flex-1 gap-0.5 text-nested font-medium"
                          title={nameOf(item)}
                        >
                          <span className="truncate">{nameOf(item)}</span>
                          <span className="truncate text-meta font-normal text-muted-foreground">
                            {item.kind === "github" && text.ciOnly + " · "}
                            {item.localUrl ? text.localUrl : text.legacy} ·{" "}
                            {item.id.slice(-6)}
                          </span>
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
            </section>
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
                {!current.shared && !isLegacy(current) && (
                  <DropdownMenuItem onSelect={() => setConfirm("rotate")}>
                    {text.rotate}
                  </DropdownMenuItem>
                )}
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
              <p className={hint}>{connectionHint(current)}</p>
              {current.shared ||
              current.needsRepositoryAccess ||
              !current.localUrl ? null : current.tested ? (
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
            {current.enabled &&
              !current.needsRepositoryAccess &&
              !isLegacy(current) &&
              current.kind !== "github" && (
                <Button
                  size="sm"
                  variant="outline"
                  className="w-fit"
                  onClick={(event) => onTriggers(event.currentTarget)}
                >
                  {text.triggers}
                </Button>
              )}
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
                  {isLegacy(current) ? (
                    <p className={hint}>{text.legacyHint}</p>
                  ) : current.shared ? (
                    <p className={hint}>{text.sharedSetup}</p>
                  ) : (
                    <p className={hint}>
                      {current.kind === "githubEvents"
                        ? githubEvents.setup
                        : current.kind === "github"
                          ? text.githubSetup
                          : text.directSetup}
                    </p>
                  )}
                  {current.localUrl && (
                    <>
                      <SecretCopy
                        label={text.localUrl}
                        copyLabel={text.copyLocalUrl}
                        value={current.localUrl}
                      />
                      {currentCopyUrl &&
                        currentCopyUrl !== current.localUrl && (
                          <SecretCopy
                            label={text.publicUrl}
                            copyLabel={text.copyPublicUrl}
                            value={currentCopyUrl}
                          />
                        )}
                      <div className="grid gap-1">
                        <label
                          htmlFor="public-origin-edit"
                          className="text-nested"
                        >
                          {text.publicOrigin}
                        </label>
                        <div className="flex gap-1">
                          <Input
                            id="public-origin-edit"
                            aria-describedby="public-origin-edit-hint"
                            type="url"
                            autoComplete="off"
                            spellCheck={false}
                            placeholder={text.publicOriginPlaceholder}
                            value={originDraft}
                            onChange={(event) =>
                              setOriginDraft(event.target.value)
                            }
                          />
                          <Button
                            size="xs"
                            variant="outline"
                            disabled={busy}
                            onClick={saveOrigin}
                          >
                            {text.publicOriginSave}
                          </Button>
                        </div>
                        <p id="public-origin-edit-hint" className={hint}>
                          {text.publicOriginHint}
                        </p>
                      </div>
                    </>
                  )}
                  {current.kind === "generic" && current.localUrl && (
                    <div className="grid gap-1">
                      <p className={hint}>
                        {current.signingVersion === 2
                          ? text.genericTimestampSetup
                          : text.genericLegacySetup}
                      </p>
                      {current.signingVersion === 2 && (
                        <p className={hint}>{text.genericEventIdHint}</p>
                      )}
                    </div>
                  )}
                  {!secret && !current.shared && current.localUrl && (
                    <p className={hint}>{text.lostSecret}</p>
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
                    {current.tested &&
                      !current.shared &&
                      !isLegacy(current) &&
                      !current.needsRepositoryAccess && (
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
              {current.enabled &&
                !current.recent.some((entry) => entry.kind === "received") && (
                  <p className={hint}>
                    {current.kind === "generic"
                      ? text.waiting
                      : text.waitingGitHub}
                  </p>
                )}
              {current.recent.length > 0 ? (
                <DeliveryList view={current} />
              ) : (
                !current.enabled && <p className={hint}>{text.noDeliveries}</p>
              )}
            </section>
          </div>
        </div>
      )}
      <Dialog
        open={catalogOpen || kind !== null}
        onOpenChange={(open) => !open && !busy && !catalog.busy && closeForm()}
      >
        <DialogContent
          data-bot-connection-form={kind ? "" : undefined}
          className={cn(
            "max-h-[90dvh] overflow-y-auto",
            !kind && !appProvider && "gap-5 sm:max-w-2xl sm:p-6",
            !kind && appProvider === "github" && "sm:max-w-lg",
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
                  ref={formHeader}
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
                      : text.directHint}
                </DialogDescription>
              </DialogHeader>
              <form className="grid min-w-0 gap-3" onSubmit={create}>
                {kind === "githubEvents" && (
                  <div className="grid min-w-0 gap-2">
                    {githubGrants.length ? (
                      <>
                        <label
                          htmlFor="event-webhook-repo"
                          className="text-nested"
                        >
                          {text.repo}
                        </label>
                        <GitHubRepositoryPicker
                          id="event-webhook-repo"
                          value={repo}
                          repositories={githubGrants}
                          disabled={busy || lookupBusy}
                          onChange={(id) => void lookupSources(id)}
                        />
                        {lookupBusy && (
                          <p role="status" className={hint}>
                            {text.loadingWebhooks}
                          </p>
                        )}
                        {repo && !lookupBusy && !currentReusable && (
                          <Button
                            type="button"
                            size="xs"
                            variant="outline"
                            className="w-fit"
                            onClick={() => void lookupSources(repo)}
                          >
                            {text.retryWebhooks}
                          </Button>
                        )}
                        {!!currentReusable?.length && (
                          <div className="grid gap-2 rounded-md border border-sidebar-border bg-card/50 p-3">
                            <p className="text-nested font-medium">
                              {text.reuseWebhook}
                            </p>
                            <p className={hint}>{text.reuseHint}</p>
                            {currentReusable.map((source) => (
                              <Button
                                key={source.id}
                                type="button"
                                variant="outline"
                                size="sm"
                                disabled={busy}
                                className="min-w-0 justify-start"
                                onClick={() =>
                                  void run({
                                    action: "attachGitHubEvents",
                                    sourceId: source.id,
                                    repositoryId: repo,
                                  })
                                }
                              >
                                <PlugsConnectedIcon />
                                <span className="truncate">
                                  {text.useWebhook}
                                </span>
                              </Button>
                            ))}
                          </div>
                        )}
                      </>
                    ) : (
                      <>
                        <p className={hint}>{text.grantBeforeWebhook}</p>
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          className="w-fit"
                          onClick={() => chooseCatalogEntry("github")}
                        >
                          {text.manageGitHubAccess}
                        </Button>
                      </>
                    )}
                  </div>
                )}
                {kind === "githubEvents" &&
                  !!currentReusable?.length &&
                  !newWebhook && (
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      className="w-fit"
                      onClick={() => setNewWebhook(true)}
                    >
                      {text.newWebhook}
                    </Button>
                  )}
                {kind === "github" && (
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
                {showCreateSetup && (
                  <>
                    {kind === "githubEvents" && !!currentReusable?.length && (
                      <h3 className="text-nested font-medium">
                        {text.newWebhook}
                      </h3>
                    )}
                    <div className="grid gap-1">
                      <label htmlFor="public-origin" className="text-nested">
                        {text.publicOrigin}
                      </label>
                      <Input
                        id="public-origin"
                        aria-describedby="public-origin-hint"
                        name="publicOrigin"
                        type="url"
                        autoComplete="off"
                        spellCheck={false}
                        placeholder={text.publicOriginPlaceholder}
                        value={originDraft}
                        onChange={(event) => setOriginDraft(event.target.value)}
                      />
                      <p id="public-origin-hint" className={hint}>
                        {text.publicOriginHint}
                      </p>
                    </div>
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
                    variant="ghost"
                    className="sm:mr-auto"
                    disabled={busy}
                    onClick={() => {
                      lookup.current++;
                      setLookupBusy(false);
                      setProblem("");
                      setKind(null);
                    }}
                  >
                    <ArrowLeftIcon />
                    {text.backToCatalog}
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    disabled={busy}
                    onClick={closeForm}
                  >
                    {text.cancel}
                  </Button>
                  {showCreateSetup && (
                    <Button type="submit" disabled={busy}>
                      {text.createPaused}
                    </Button>
                  )}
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
              onGithubCi={() => openForm("github")}
              onGithubEvents={() => openForm("githubEvents")}
            />
          ) : (
            <BotConnectorCatalog
              onSelect={chooseCatalogEntry}
              onWebhook={openForm}
            />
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
                  ? current.kind === "generic" &&
                    current.localUrl &&
                    current.signingVersion !== 2
                    ? text.rotateToTimestampHint
                    : text.rotateHint
                  : current.shared
                    ? text.removeSharedHint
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
