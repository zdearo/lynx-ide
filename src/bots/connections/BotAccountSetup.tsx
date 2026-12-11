import { useEffect, useId, useRef, useState } from "react";
import {
  ArrowLeftIcon,
  ArrowUpRightIcon,
  CheckCircleIcon,
  GitBranchIcon,
  InfoIcon,
  XIcon,
} from "@phosphor-icons/react";

import {
  commands,
  type CatalogAccountView,
  type CatalogView,
} from "@/bindings";
import { BotConnectorMark } from "@/bots/connections/BotConnectorMark";
import { GitHubRepositoryPicker } from "@/bots/connections/GitHubRepositoryPicker";
import type { AppProvider } from "@/bots/connections/bot-catalog-model";
import { useBotCatalog } from "@/bots/connections/use-bot-catalog";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { CaretDownIcon } from "@/components/icons/line-icons";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { cn } from "@/lib/utils";
import { unwrap } from "@/lib/ipc-result";
import { botCatalog } from "@/ui-copy/bot-catalog";
import { botTriggers } from "@/ui-copy/bot-triggers";

const text = botCatalog.account;
const hint = "text-meta leading-relaxed text-muted-foreground";
type Catalog = ReturnType<typeof useBotCatalog>;

export function BotAccountDisconnectResult({
  provider,
  remoteRevoked,
  official = false,
}: {
  provider: AppProvider;
  remoteRevoked: boolean;
  official?: boolean;
}) {
  const [openFailed, setOpenFailed] = useState(false);
  return (
    <div className="grid gap-1.5 rounded-md border border-sidebar-border bg-card/50 p-2.5">
      <div role="status" className="grid gap-0.5">
        <p className="text-nested font-medium">{text.disconnected}</p>
        <p className={hint}>
          {provider === "github"
            ? official
              ? remoteRevoked
                ? text.officialDisconnected
                : text.officialDisconnectUnconfirmed
              : text.disconnectGitHub
            : remoteRevoked
              ? text.disconnectRevoked
              : text.disconnectUnconfirmed}
        </p>
      </div>
      {provider === "github" && (
        <Button
          size="xs"
          variant="outline"
          type="button"
          className="w-fit"
          onClick={() =>
            void unwrap(
              commands.openLink(text.githubAuthorizationSettingsUrl),
            ).then(
              () => setOpenFailed(false),
              () => setOpenFailed(true),
            )
          }
        >
          {text.githubAuthorizationSettings} <ArrowUpRightIcon />
        </Button>
      )}
      {openFailed && (
        <p role="alert" className="text-meta text-destructive">
          {text.githubAuthorizationSettingsFailed}
        </p>
      )}
    </div>
  );
}

function GitHubSteps({ step }: { step: number }) {
  return (
    <ol
      aria-label={text.githubSetup}
      className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-sidebar-border pb-3"
    >
      {text.githubSteps.map((label, index) => (
        <li
          key={label}
          aria-current={step === index ? "step" : undefined}
          className={cn(
            "flex items-center gap-1.5 text-meta text-muted-foreground",
            step === index && "font-medium text-foreground",
          )}
        >
          <span
            aria-hidden="true"
            className={cn(
              "grid size-5 shrink-0 place-items-center rounded-full bg-muted",
              step === index && "bg-primary/15 text-primary",
            )}
          >
            {step > index ? (
              <CheckCircleIcon className="size-3.5" />
            ) : (
              index + 1
            )}
          </span>
          {label}
        </li>
      ))}
    </ol>
  );
}

function AccountSignIn({
  provider,
  catalog,
  onConnected,
}: {
  provider: AppProvider;
  catalog: Catalog;
  onConnected?: () => void;
}) {
  const [code, setCode] = useState("");
  const { view, initialError, problem, busy, run, reopen } = catalog;
  const github = provider === "github";
  const prompt = view?.prompt;
  const ownPrompt = prompt?.provider === provider ? prompt : null;
  const unavailable = github && view && !view.officialGithubReady;
  const connected = view?.accounts.find(
    (account) => account.provider === provider,
  );
  const codeReady = /^[a-zA-Z0-9_-]{43}$/.test(code.trim());
  const notify = useRef(onConnected);
  useEffect(() => {
    notify.current = onConnected;
  }, [onConnected]);
  useEffect(() => {
    if (connected) notify.current?.();
  }, [connected]);
  return (
    <div className="grid min-w-0 gap-3">
      {github && !unavailable && !connected && view && (
        <GitHubSteps step={ownPrompt ? 1 : 0} />
      )}
      {problem && (
        <p role="alert" className="text-meta text-destructive">
          {problem}
        </p>
      )}
      {initialError ? (
        <div className="flex flex-wrap items-center gap-2">
          <p role="alert" className="text-meta text-destructive">
            {text.loadError}
          </p>
          <Button
            variant="outline"
            size="xs"
            disabled={busy}
            onClick={() => void run({ action: "list" })}
          >
            {text.retry}
          </Button>
        </div>
      ) : connected ? (
        <p role="status" className={hint}>
          {text.signedInWithoutAccess}
        </p>
      ) : unavailable ? (
        <div className="flex gap-2 rounded-md border border-sidebar-border bg-card/50 p-3">
          <InfoIcon
            aria-hidden="true"
            className="size-4 shrink-0 text-muted-foreground"
          />
          <div className="grid gap-1">
            <p className="text-nested font-medium">{text.githubUnavailable}</p>
            <p className={hint}>{text.officialGitHubUnavailable}</p>
          </div>
        </div>
      ) : ownPrompt ? (
        <form
          className="grid gap-3"
          onSubmit={async (event) => {
            event.preventDefault();
            if (busy || (ownPrompt.needsConnectionCode && !codeReady)) return;
            const next = await run(
              ownPrompt.needsConnectionCode
                ? {
                    action: "finishGitHub",
                    flowId: ownPrompt.id,
                    code: code.trim(),
                  }
                : { action: "poll", flowId: ownPrompt.id },
            );
            if (next?.accounts.some((account) => account.provider === provider))
              setCode("");
          }}
        >
          {ownPrompt.needsConnectionCode ? (
            <>
              <p className={hint}>{text.officialConnectionCodeHint}</p>
              <label className="grid gap-1.5 text-nested font-medium">
                {text.officialConnectionCode}
                <Input
                  value={code}
                  onChange={(event) => setCode(event.currentTarget.value)}
                  placeholder={text.officialConnectionCodePlaceholder}
                  className="font-mono font-normal"
                  autoComplete="off"
                  autoCapitalize="off"
                  spellCheck={false}
                  maxLength={48}
                  required
                  disabled={busy}
                />
              </label>
            </>
          ) : (
            <p role="status" className={hint}>
              {text.redirectHint}
            </p>
          )}
          <div className="flex flex-wrap items-center gap-2">
            <Button
              type="submit"
              size="sm"
              disabled={busy || (ownPrompt.needsConnectionCode && !codeReady)}
            >
              {ownPrompt.needsConnectionCode
                ? text.verifyGitHubCode
                : text.finish}
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={busy}
              onClick={() => void reopen()}
            >
              {text.openBrowser} <ArrowUpRightIcon />
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={busy}
              onClick={() => {
                setCode("");
                void run({ action: "cancel", flowId: ownPrompt.id });
              }}
            >
              {text.cancel}
            </Button>
          </div>
        </form>
      ) : prompt ? (
        <div className="flex flex-wrap items-center gap-2">
          <p className={hint}>{text.otherSignIn}</p>
          <Button
            size="xs"
            variant="outline"
            disabled={busy}
            onClick={() => void run({ action: "cancel", flowId: prompt.id })}
          >
            {text.cancel}
          </Button>
        </div>
      ) : (
        <Button
          type="button"
          size="sm"
          className="w-fit"
          disabled={busy || !view}
          onClick={() => void run({ action: "start", provider })}
        >
          {github ? text.githubConnect : text.connect} <ArrowUpRightIcon />
        </Button>
      )}
    </div>
  );
}

function AccountHeader({
  provider,
  description,
}: {
  provider: AppProvider;
  description: string;
}) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => heading.current?.focus(), [provider]);
  return (
    <DialogHeader className="pr-7">
      <div className="flex items-center gap-3">
        <div className="grid size-9 shrink-0 place-items-center rounded-lg border border-sidebar-border bg-card">
          <BotConnectorMark entry={provider} className="size-5" />
        </div>
        <div className="min-w-0 space-y-1.5">
          <DialogTitle ref={heading} tabIndex={-1} className="outline-none">
            {botCatalog.providers[provider].label}
          </DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </div>
      </div>
    </DialogHeader>
  );
}

export function ProfileAccountSetup({
  provider,
  catalog,
  onClose,
}: {
  provider: AppProvider;
  catalog: Catalog;
  onClose: () => void;
}) {
  const [confirm, setConfirm] = useState(false);
  const [result, setResult] = useState<{
    official: boolean;
    remoteRevoked: boolean;
  }>();
  const account = catalog.view?.accounts.find(
    (item) => item.provider === provider,
  );
  const { busy, run } = catalog;
  const disconnectHint =
    provider === "github"
      ? account?.officialGithub
        ? text.officialDisconnectHint
        : text.disconnectGitHubHint
      : text.disconnectHint;
  return (
    <>
      <AccountHeader
        provider={provider}
        description={confirm && account ? disconnectHint : text.profileIntro}
      />
      {!account ? (
        <>
          {result && (
            <BotAccountDisconnectResult provider={provider} {...result} />
          )}
          <AccountSignIn
            provider={provider}
            catalog={catalog}
            onConnected={() => setResult(undefined)}
          />
        </>
      ) : (
        <div className="grid gap-3">
          <div className="flex min-w-0 items-start justify-between gap-2 rounded-md border border-sidebar-border bg-card/50 p-3">
            <div className="min-w-0">
              <p className="truncate text-ui font-medium">{account.label}</p>
              <p className={hint}>{text.usedBy(account.usedBy.length)}</p>
              {account.usedBy.length > 0 && (
                <p className="break-words text-nested">
                  {account.usedBy.join(", ")}
                </p>
              )}
            </div>
            <span className="text-meta text-muted-foreground">
              {text.connected}
            </span>
          </div>
          {catalog.problem && (
            <p role="alert" className="text-meta text-destructive">
              {catalog.problem}
            </p>
          )}
          {confirm && (
            <p className="text-nested font-medium">{text.disconnectTitle}</p>
          )}
          <div className="flex flex-wrap gap-2">
            {confirm && (
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                onClick={() => setConfirm(false)}
              >
                {text.cancelDisconnect}
              </Button>
            )}
            <Button
              type="button"
              size="sm"
              variant={confirm ? "destructive" : "outline"}
              disabled={busy}
              onClick={async () => {
                if (!confirm) {
                  setConfirm(true);
                  return;
                }
                const next = await run({
                  action: "disconnect",
                  accountId: account.id,
                });
                if (
                  !next ||
                  next.accounts.some((item) => item.id === account.id)
                )
                  return;
                setConfirm(false);
                setResult({
                  official: account.officialGithub,
                  remoteRevoked: next.remoteRevoked,
                });
              }}
            >
              {text.disconnect}
            </Button>
          </div>
        </div>
      )}
      <DialogFooter>
        <Button variant="outline" onClick={onClose} disabled={busy}>
          {text.close}
        </Button>
      </DialogFooter>
    </>
  );
}

function InlineAccountSignIn({
  provider,
  refresh,
}: {
  provider: AppProvider;
  refresh: () => void;
}) {
  const catalog = useBotCatalog(null);
  return (
    <AccountSignIn
      provider={provider}
      catalog={catalog}
      onConnected={refresh}
    />
  );
}

function RepositoryGrants({
  catalog,
  account,
}: {
  catalog: Catalog;
  account: CatalogAccountView;
}) {
  const id = useId();
  const permissionId = useId();
  const [rows, setRows] = useState<CatalogView["repositories"]>();
  const [repository, setRepository] = useState("");
  const [canComment, setCanComment] = useState(false);
  const [loading, setLoading] = useState(false);
  const { run, busy } = catalog;
  useEffect(() => {
    const timer = window.setTimeout(() => {
      setLoading(true);
      void run({ action: "repositories", accountId: account.id }).then(
        (next) => {
          if (next) setRows(next.repositories);
          setLoading(false);
        },
      );
    }, 0);
    return () => window.clearTimeout(timer);
  }, [account.id, run]);

  const choices = rows?.filter(
    (row) => !account.grants.some((grant) => grant.id === row.id),
  );
  return (
    <div className="grid min-w-0 gap-3" data-bot-repository-grants>
      {account.grants.length > 0 && (
        <ul
          aria-label={text.grants}
          className="divide-y divide-sidebar-border rounded-md border border-sidebar-border bg-card/50"
        >
          {account.grants.map((grant) => (
            <li
              key={grant.id}
              className="flex min-w-0 items-center gap-2 p-2.5"
            >
              <GitBranchIcon
                aria-hidden="true"
                className="size-4 shrink-0 text-muted-foreground"
              />
              <div className="min-w-0 flex-1">
                <p
                  className="truncate text-nested font-medium"
                  title={grant.label}
                >
                  {grant.label}
                </p>
                <p className={hint}>
                  {grant.canComment ? text.readAndComment : text.readOnly}
                </p>
              </div>
              {account.officialGithub && (
                <Switch
                  aria-label={text.commentFor(grant.label)}
                  checked={grant.canComment}
                  disabled={busy}
                  onCheckedChange={(allowed) =>
                    void run({
                      action: "assign",
                      accountId: account.id,
                      repositoryId: grant.id,
                      canComment: allowed,
                    })
                  }
                />
              )}
              <TooltipIconButton
                label={text.revokeRepository(grant.label)}
                disabled={busy}
                onClick={() =>
                  void run({
                    action: "revokeRepository",
                    accountId: account.id,
                    repositoryId: grant.id,
                  })
                }
              >
                <XIcon />
              </TooltipIconButton>
            </li>
          ))}
        </ul>
      )}
      <div className="grid gap-2">
        <div className="flex items-center justify-between gap-2">
          <label htmlFor={id} className="text-nested font-medium">
            {text.repository}
          </label>
          <Button
            type="button"
            size="xs"
            variant="ghost"
            disabled={busy || loading}
            onClick={async () => {
              setLoading(true);
              try {
                const next = await run({
                  action: "repositories",
                  accountId: account.id,
                });
                if (next) setRows(next.repositories);
              } finally {
                setLoading(false);
              }
            }}
          >
            {text.refreshRepositories}
          </Button>
        </div>
        {loading && !rows ? (
          <p role="status" className={hint}>
            {text.loadingRepositories}
          </p>
        ) : choices?.length ? (
          <>
            <GitHubRepositoryPicker
              id={id}
              value={repository}
              repositories={choices}
              disabled={busy}
              onChange={setRepository}
            />
            {account.officialGithub && (
              <div className="flex items-center justify-between gap-3 rounded-md border border-sidebar-border px-3 py-2">
                <label htmlFor={permissionId} className="text-nested">
                  {text.allowComments}
                </label>
                <Switch
                  id={permissionId}
                  checked={canComment}
                  disabled={busy}
                  onCheckedChange={setCanComment}
                />
              </div>
            )}
            <Button
              type="button"
              size="sm"
              className="w-fit"
              disabled={busy || !choices.some((row) => row.id === repository)}
              onClick={async () => {
                const next = await run({
                  action: "assign",
                  accountId: account.id,
                  repositoryId: repository,
                  canComment,
                });
                if (next) {
                  setRepository("");
                  setCanComment(false);
                }
              }}
            >
              {text.grant}
            </Button>
          </>
        ) : rows ? (
          <p role="status" className={hint}>
            {rows.length ? text.allGranted : text.noRepositories}
          </p>
        ) : null}
      </div>
    </div>
  );
}

export function BotAccountSetup({
  provider,
  catalog,
  onBack,
  onClose,
  onGithubRelay,
  onGithubEvents,
}: {
  provider: AppProvider;
  catalog: Catalog;
  onBack: () => void;
  onClose: () => void;
  onGithubRelay: () => void;
  onGithubEvents: () => void;
}) {
  const { view, busy, problem, initialError, run } = catalog;
  const account = view?.accounts.find((item) => item.provider === provider);
  const github = provider === "github";
  return (
    <>
      <AccountHeader
        provider={provider}
        description={account ? text.botGrantIntro : text.botConnectIntro}
      />
      {problem && (
        <p role="alert" className="text-meta text-destructive">
          {problem}
        </p>
      )}
      {initialError ? (
        <div className="flex flex-wrap items-center gap-2">
          <p role="alert" className="text-meta text-destructive">
            {text.loadError}
          </p>
          <Button
            size="xs"
            variant="outline"
            disabled={busy}
            onClick={() => void run({ action: "list" })}
          >
            {text.retry}
          </Button>
        </div>
      ) : !view ? null : account ? (
        <>
          <div className="flex min-w-0 items-center justify-between gap-2 rounded-md border border-sidebar-border bg-card/50 p-3">
            <p className="truncate text-nested font-medium">{account.label}</p>
            <span className="shrink-0 text-meta text-muted-foreground">
              {text.profileBadge}
            </span>
          </div>
          {github ? (
            <RepositoryGrants
              key={account.id}
              catalog={catalog}
              account={account}
            />
          ) : (
            <div className="grid gap-2">
              <p className={hint}>{text.providerGrant[provider]}</p>
              <p role="status" className={hint}>
                {account.assigned ? text.granted : text.noGrant}
              </p>
              <Button
                size="sm"
                className="w-fit"
                variant={account.assigned ? "outline" : "default"}
                disabled={busy}
                onClick={() =>
                  void run(
                    account.assigned
                      ? { action: "revoke", accountId: account.id }
                      : {
                          action: "assign",
                          accountId: account.id,
                          repositoryId: null,
                          canComment: false,
                        },
                  )
                }
              >
                {account.assigned ? text.revoke : text.grant}
              </Button>
            </div>
          )}
        </>
      ) : (
        <InlineAccountSignIn
          provider={provider}
          refresh={() => void run({ action: "list" })}
        />
      )}
      {github && (
        <details className="group min-w-0 border-t border-sidebar-border pt-2">
          <summary className="flex cursor-pointer list-none items-center justify-between gap-2 rounded-md py-1.5 text-nested text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring [&::-webkit-details-marker]:hidden">
            {text.githubWebhookOptions}
            <CaretDownIcon className="size-3.5 transition-transform group-open:rotate-180" />
          </summary>
          <div className="grid gap-3 pt-2">
            <div className="grid gap-1.5">
              <Button
                variant="outline"
                size="sm"
                className="w-fit"
                disabled={busy}
                onClick={onGithubEvents}
              >
                {botTriggers.githubEvents.connect}
              </Button>
              <p className={hint}>{botTriggers.githubEvents.buttonHint}</p>
            </div>
            <div className="grid gap-1.5">
              <Button
                variant="outline"
                size="sm"
                className="w-fit"
                disabled={busy}
                onClick={onGithubRelay}
              >
                {text.githubWebhook}
              </Button>
              <p className={hint}>{text.githubWebhookHint}</p>
            </div>
          </div>
        </details>
      )}
      <DialogFooter>
        <Button variant="ghost" onClick={onBack} disabled={busy}>
          <ArrowLeftIcon /> {text.back}
        </Button>
        <Button variant="outline" onClick={onClose} disabled={busy}>
          {text.close}
        </Button>
      </DialogFooter>
    </>
  );
}
