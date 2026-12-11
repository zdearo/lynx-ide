import { useEffect, useRef, useState } from "react";
import {
  ArrowLeftIcon,
  ArrowUpRightIcon,
  CheckCircleIcon,
} from "@phosphor-icons/react";

import { commands, type CatalogView } from "@/bindings";
import type { AppProvider } from "@/bots/connections/bot-catalog-model";
import type { useBotCatalog } from "@/bots/connections/use-bot-catalog";
import { Button } from "@/components/ui/button";
import {
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { unwrap } from "@/lib/ipc-result";
import { botCatalog } from "@/ui-copy/bot-catalog";
import { botTriggers } from "@/ui-copy/bot-triggers";

const text = botCatalog.account;
const hint = "text-meta leading-relaxed text-muted-foreground";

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

export function BotAccountSetup({
  provider,
  catalog,
  onBack,
  onClose,
  onGithubRelay,
  onGithubEvents,
}: {
  provider: AppProvider;
  catalog: ReturnType<typeof useBotCatalog>;
  onBack: () => void;
  onClose: () => void;
  onGithubRelay: () => void;
  onGithubEvents: () => void;
}) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => heading.current?.focus(), [provider]);
  const [clientId, setClientId] = useState("");
  const [connectionCode, setConnectionCode] = useState("");
  const [useOwnApp, setUseOwnApp] = useState(false);
  const [repository, setRepository] = useState("");
  const [confirmDisconnect, setConfirmDisconnect] = useState(false);
  const [disconnectResult, setDisconnectResult] = useState<{
    provider: AppProvider;
    remoteRevoked: boolean;
    official: boolean;
  }>();
  const [copyFailed, setCopyFailed] = useState(false);
  const [guideFailed, setGuideFailed] = useState(false);
  const [copiedCode, setCopiedCode] = useState<string | null>(null);
  const [repoSource, setRepoSource] = useState<{
    accountId: string;
    rows: CatalogView["repositories"];
  }>();
  const { view, busy, problem, initialError, run, reopen } = catalog;
  const account = view?.accounts.find((item) => item.provider === provider);
  const prompt = view?.prompt;
  const ownPrompt = prompt?.provider === provider ? prompt : null;
  const name = botCatalog.providers[provider].label;
  const officialAvailable = provider === "github" && view?.officialGithubReady;
  const needClientId =
    provider === "github" &&
    (useOwnApp || (!officialAvailable && !view?.githubConfigured));
  const githubAccess = account?.officialGithub
    ? text.officialGitHubGrant
    : text.providerGrant.github;
  const repositories =
    repoSource && repoSource.accountId === account?.id
      ? repoSource.rows
      : undefined;
  const hasRepositories = !!repositories?.length;
  const repoSelected = repositories?.some((item) => item.id === repository);

  return (
    <>
      <DialogHeader>
        <DialogTitle ref={heading} tabIndex={-1} className="outline-none">
          {name}
        </DialogTitle>
        <DialogDescription>
          {confirmDisconnect && account
            ? provider === "github"
              ? account.officialGithub
                ? text.officialDisconnectHint
                : text.disconnectGitHubHint
              : text.disconnectHint
            : account
              ? account.assigned
                ? text.reviewHint
                : text.preGrantHint
              : text.intro}
        </DialogDescription>
      </DialogHeader>
      {initialError && (
        <p role="alert" className="text-meta text-destructive">
          {text.loadError}
        </p>
      )}
      {problem && (
        <p role="alert" className="text-meta text-destructive">
          {problem}
        </p>
      )}
      {!account && !ownPrompt && disconnectResult?.provider === provider && (
        <BotAccountDisconnectResult {...disconnectResult} />
      )}
      {confirmDisconnect && account ? (
        <div className="grid gap-2 rounded-md border border-sidebar-border bg-card/50 p-2.5">
          <h3 className="text-nested font-medium">{text.disconnectTitle}</h3>
          <div className="flex flex-wrap justify-end gap-1.5">
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => setConfirmDisconnect(false)}
            >
              {text.cancelDisconnect}
            </Button>
            <Button
              type="button"
              size="sm"
              variant="destructive"
              disabled={busy}
              onClick={async () => {
                const next = await run({
                  action: "disconnect",
                  accountId: account.id,
                });
                if (
                  !next ||
                  next.accounts.some((item) => item.id === account.id)
                )
                  return;
                setDisconnectResult({
                  provider,
                  remoteRevoked: next.remoteRevoked,
                  official: account.officialGithub,
                });
                setClientId("");
                setRepository("");
                setRepoSource(undefined);
                setConfirmDisconnect(false);
              }}
            >
              {text.disconnect}
            </Button>
          </div>
        </div>
      ) : account ? (
        <div className="grid min-w-0 gap-3">
          <dl className="grid gap-2 rounded-md border border-sidebar-border bg-card/50 p-2.5">
            <div className="grid min-w-0 gap-0.5">
              <dt className={hint}>{text.account}</dt>
              <dd className="break-all text-ui font-medium">{account.label}</dd>
            </div>
            <div className="grid min-w-0 gap-0.5">
              <dt className={hint}>{text.grants}</dt>
              <dd className="break-all text-nested">
                {account.assigned
                  ? account.repository || text.providerGrant[provider]
                  : text.noGrant}
              </dd>
            </div>
          </dl>
          <p className={hint}>{text.onlyChat}</p>
          {account.assigned ? (
            <div className="grid gap-1">
              <p className="flex items-center gap-1.5 text-nested">
                <CheckCircleIcon aria-hidden="true" className="size-4" />
                {text.granted}
              </p>
              {provider === "github" && <p className={hint}>{githubAccess}</p>}
            </div>
          ) : provider === "github" ? (
            <div className="grid min-w-0 gap-2">
              {!hasRepositories ? (
                <Button
                  size="sm"
                  variant="outline"
                  disabled={busy}
                  onClick={async () => {
                    const next = await run({
                      action: "repositories",
                      accountId: account.id,
                    });
                    if (next) {
                      setRepository("");
                      setRepoSource({
                        accountId: account.id,
                        rows: next.repositories,
                      });
                    }
                  }}
                >
                  {text.loadRepositories}
                </Button>
              ) : (
                <label className="grid gap-1 text-nested">
                  {text.repository}
                  <select
                    className="h-8 min-w-0 rounded-md border border-input bg-background px-2 text-ui focus-visible:outline-2 focus-visible:outline-ring"
                    value={repository}
                    disabled={busy}
                    onChange={(event) => setRepository(event.target.value)}
                  >
                    <option value="">{text.selectRepository}</option>
                    {repositories?.map((item) => (
                      <option value={item.id} key={item.id}>
                        {item.label}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {repositories?.length === 0 && !problem && (
                <p className={hint}>{text.noRepositories}</p>
              )}
              <p className={hint}>{text.repositoryHint}</p>
              <p className={hint}>{githubAccess}</p>
            </div>
          ) : (
            <p className={hint}>{text.providerGrant[provider]}</p>
          )}
          <div className="flex flex-wrap gap-1.5">
            {account.assigned ? (
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                onClick={() => {
                  setRepository("");
                  setRepoSource(undefined);
                  void run({ action: "revoke", accountId: account.id });
                }}
              >
                {text.revoke}
              </Button>
            ) : (
              <Button
                size="sm"
                disabled={busy || (provider === "github" && !repoSelected)}
                onClick={() =>
                  void run({
                    action: "assign",
                    accountId: account.id,
                    repositoryId: provider === "github" ? repository : null,
                  })
                }
              >
                {text.grant}
              </Button>
            )}
            <Button
              size="sm"
              variant="ghost"
              disabled={busy}
              onClick={() => setConfirmDisconnect(true)}
            >
              {text.disconnect}
            </Button>
          </div>
        </div>
      ) : ownPrompt ? (
        <div className="grid gap-2 rounded-md border border-sidebar-border bg-card/50 p-2.5">
          <p role="status" className="text-nested font-medium">
            {text.pending}
          </p>
          <p className={hint}>
            {ownPrompt.needsConnectionCode
              ? text.officialConnectionCodeHint
              : text.redirectHint}
          </p>
          {ownPrompt.needsConnectionCode && (
            <label className="grid gap-1 text-nested">
              {text.officialConnectionCode}
              <Input
                value={connectionCode}
                onChange={(event) =>
                  setConnectionCode(event.currentTarget.value)
                }
                autoComplete="off"
                spellCheck={false}
                maxLength={48}
                disabled={busy}
              />
            </label>
          )}
          {ownPrompt.code && (
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="text-meta">{text.code}</span>
              <code className="rounded-sm bg-muted px-2 py-1 text-ui">
                {ownPrompt.code}
              </code>
              <Button
                size="xs"
                variant="outline"
                onClick={async () => {
                  try {
                    await navigator.clipboard.writeText(ownPrompt.code ?? "");
                    setCopiedCode(ownPrompt.code);
                    setCopyFailed(false);
                  } catch {
                    setCopiedCode(null);
                    setCopyFailed(true);
                  }
                }}
              >
                {copiedCode !== null && copiedCode === ownPrompt.code
                  ? text.copied
                  : text.copyCode}
              </Button>
            </div>
          )}
          {copyFailed && (
            <p role="alert" className="text-meta text-destructive">
              {text.copyError}
            </p>
          )}
          <div className="flex flex-wrap gap-1.5">
            <Button
              variant="outline"
              size="xs"
              disabled={busy}
              onClick={() => void reopen()}
            >
              {text.openBrowser} <ArrowUpRightIcon />
            </Button>
            <Button
              variant="outline"
              size="xs"
              disabled={
                busy ||
                (ownPrompt.needsConnectionCode &&
                  connectionCode.trim().length !== 43)
              }
              onClick={() => {
                if (ownPrompt.needsConnectionCode) {
                  void run({
                    action: "finishGitHub",
                    flowId: ownPrompt.id,
                    code: connectionCode.trim(),
                  }).then((result) => {
                    if (result) setConnectionCode("");
                  });
                } else {
                  void run({ action: "poll", flowId: ownPrompt.id });
                }
              }}
            >
              {text.finish}
            </Button>
            <Button
              variant="ghost"
              size="xs"
              disabled={busy}
              onClick={() => {
                setConnectionCode("");
                void run({ action: "cancel", flowId: ownPrompt.id });
              }}
            >
              {text.cancel}
            </Button>
          </div>
        </div>
      ) : (
        <form
          className="grid min-w-0 gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            setDisconnectResult(undefined);
            void run({
              action: "start",
              provider,
              clientId: needClientId ? clientId.trim() : null,
            });
          }}
        >
          {officialAvailable && !useOwnApp && (
            <p className={hint}>{text.officialGitHubGrant}</p>
          )}
          {provider === "github" && view && !officialAvailable && (
            <p className={hint}>{text.officialGitHubUnavailable}</p>
          )}
          {needClientId && (
            <label className="grid gap-1 text-nested">
              {text.clientId}
              <Input
                type="text"
                autoComplete="off"
                spellCheck={false}
                value={clientId}
                required
                maxLength={100}
                disabled={busy || !view || !!prompt}
                onChange={(event) => setClientId(event.target.value)}
              />
              <span className={hint}>{text.clientIdHint}</span>
            </label>
          )}
          {needClientId && view && (
            <details className="rounded-md border border-sidebar-border p-2.5">
              <summary className="cursor-pointer text-nested font-medium">
                {text.githubAppGuide}
              </summary>
              <ol className="my-2 grid list-decimal gap-1 pl-4 text-meta text-muted-foreground">
                {text.githubAppSteps.map((step) => (
                  <li key={step}>{step}</li>
                ))}
              </ol>
              <Button
                type="button"
                size="xs"
                variant="outline"
                className="w-fit"
                onClick={() =>
                  void unwrap(commands.openLink(text.githubAppDocsUrl)).then(
                    () => setGuideFailed(false),
                    () => setGuideFailed(true),
                  )
                }
              >
                {text.githubDocs} <ArrowUpRightIcon />
              </Button>
              {guideFailed && (
                <p role="alert" className="mt-2 text-meta text-destructive">
                  {text.error}
                </p>
              )}
            </details>
          )}
          <Button
            type="submit"
            size="sm"
            className="w-fit"
            disabled={
              busy || !view || !!prompt || (needClientId && !clientId.trim())
            }
          >
            {text.connect} <ArrowUpRightIcon />
          </Button>
          <p className={hint}>{prompt ? text.otherSignIn : text.tls}</p>
          {officialAvailable && (
            <Button
              type="button"
              size="xs"
              variant="ghost"
              className="w-fit"
              disabled={busy || !!prompt}
              onClick={() => setUseOwnApp(!useOwnApp)}
            >
              {useOwnApp ? text.useOfficialGitHub : text.useOwnGitHubApp}
            </Button>
          )}
          {initialError && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              className="w-fit"
              disabled={busy}
              onClick={() => void run({ action: "list" })}
            >
              {text.retry}
            </Button>
          )}
        </form>
      )}
      {provider === "github" && (
        <div className="grid gap-3 border-t border-sidebar-border pt-3">
          <div className="grid gap-1.5">
            <p className={hint}>{botTriggers.githubEvents.buttonHint}</p>
            <Button
              variant="outline"
              size="sm"
              className="w-fit"
              disabled={busy}
              onClick={onGithubEvents}
            >
              {botTriggers.githubEvents.connect}
            </Button>
          </div>
          <div className="grid gap-1.5">
            <p className={hint}>{text.githubWebhookHint}</p>
            <Button
              variant="outline"
              size="sm"
              className="w-fit"
              disabled={busy}
              onClick={onGithubRelay}
            >
              {text.githubWebhook}
            </Button>
          </div>
        </div>
      )}
      <DialogFooter>
        <Button variant="ghost" onClick={onBack}>
          <ArrowLeftIcon /> {text.back}
        </Button>
        <Button variant="outline" onClick={onClose}>
          {text.close}
        </Button>
      </DialogFooter>
    </>
  );
}
