import { useEffect, useId, useRef, useState } from "react";
import {
  ArrowLeftIcon,
  ArrowUpRightIcon,
  CheckCircleIcon,
  InfoIcon,
} from "@phosphor-icons/react";

import { commands, type CatalogView } from "@/bindings";
import { BotConnectorMark } from "@/bots/connections/BotConnectorMark";
import { GitHubRepositoryPicker } from "@/bots/connections/GitHubRepositoryPicker";
import type { AppProvider } from "@/bots/connections/bot-catalog-model";
import type { useBotCatalog } from "@/bots/connections/use-bot-catalog";
import { Button } from "@/components/ui/button";
import {
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { CaretDownIcon } from "@/components/icons/line-icons";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";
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
  const repositoryId = useId();
  const [connectionCode, setConnectionCode] = useState("");
  const [repository, setRepository] = useState("");
  const [confirmDisconnect, setConfirmDisconnect] = useState(false);
  const [disconnectResult, setDisconnectResult] = useState<{
    provider: AppProvider;
    remoteRevoked: boolean;
    official: boolean;
  }>();
  const [repoSource, setRepoSource] = useState<{
    accountId: string;
    rows: CatalogView["repositories"];
  }>();
  const [loadingRepositories, setLoadingRepositories] = useState(false);
  const { view, busy, problem, initialError, run, reopen } = catalog;
  const github = provider === "github";
  const account = view?.accounts.find((item) => item.provider === provider);
  const prompt = view?.prompt;
  const ownPrompt = prompt?.provider === provider ? prompt : null;
  const name = botCatalog.providers[provider].label;
  const officialAvailable = github && view?.officialGithubReady;
  const githubAccess = account?.officialGithub
    ? text.officialGitHubGrant
    : text.providerGrant.github;
  const repositories =
    repoSource && repoSource.accountId === account?.id
      ? repoSource.rows
      : undefined;
  const repoSelected = repositories?.some((item) => item.id === repository);
  const trimmedCode = connectionCode.trim();
  const codeReady = /^[a-zA-Z0-9_-]{43}$/.test(trimmedCode);
  const step = account ? 2 : ownPrompt ? 1 : 0;
  const description =
    confirmDisconnect && account
      ? github
        ? account.officialGithub
          ? text.officialDisconnectHint
          : text.disconnectGitHubHint
        : text.disconnectHint
      : account
        ? account.assigned
          ? github
            ? text.githubGrantedHint
            : text.reviewHint
          : github
            ? text.githubGrantHint
            : text.preGrantHint
        : github && ownPrompt
          ? text.officialConnectionCodeHint
          : github
            ? text.githubIntro
            : text.intro;

  async function loadRepositories(accountId: string) {
    setLoadingRepositories(true);
    try {
      const next = await run({ action: "repositories", accountId });
      if (!next) return;
      setRepoSource({ accountId, rows: next.repositories });
      setRepository((current) =>
        next.repositories.some((row) => row.id === current) ? current : "",
      );
    } finally {
      setLoadingRepositories(false);
    }
  }

  async function finishGithub(flowId: string) {
    if (!codeReady || busy) return;
    const next = await run({
      action: "finishGitHub",
      flowId,
      code: trimmedCode,
    });
    const linked = next?.accounts.find((item) => item.provider === "github");
    if (!linked) return;
    setConnectionCode("");
    if (!linked.assigned) await loadRepositories(linked.id);
  }

  return (
    <>
      <DialogHeader className={github ? "pr-7" : undefined}>
        {github ? (
          <div className="flex items-center gap-3">
            <div className="grid size-9 shrink-0 place-items-center rounded-lg border border-sidebar-border bg-card">
              <BotConnectorMark entry="github" className="size-5" />
            </div>
            <div className="min-w-0 space-y-1.5">
              <DialogTitle ref={heading} tabIndex={-1} className="outline-none">
                {name}
              </DialogTitle>
              <DialogDescription>{description}</DialogDescription>
            </div>
          </div>
        ) : (
          <>
            <DialogTitle ref={heading} tabIndex={-1} className="outline-none">
              {name}
            </DialogTitle>
            <DialogDescription>{description}</DialogDescription>
          </>
        )}
      </DialogHeader>
      {github &&
        !confirmDisconnect &&
        !account?.assigned &&
        (officialAvailable || ownPrompt) && <GitHubSteps step={step} />}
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
        <div className="grid gap-3 rounded-md border border-sidebar-border bg-card/50 p-3">
          <h3 className="text-nested font-medium">{text.disconnectTitle}</h3>
          <div className="flex flex-wrap justify-end gap-2">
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
          <dl className="grid min-w-0 gap-2 rounded-md border border-sidebar-border bg-card/50 p-3">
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
          {account.assigned ? (
            <div className="grid gap-1.5">
              <p
                role="status"
                className="flex items-center gap-1.5 text-nested"
              >
                <CheckCircleIcon aria-hidden="true" className="size-4" />
                {text.granted}
              </p>
              {github && <p className={hint}>{githubAccess}</p>}
              {!account.officialGithub && (
                <p className={hint}>{text.onlyChat}</p>
              )}
            </div>
          ) : github ? (
            <div className="grid min-w-0 gap-2">
              {repositories?.length ? (
                <>
                  <div className="flex items-center justify-between gap-2">
                    <label
                      htmlFor={repositoryId}
                      className="text-nested font-medium"
                    >
                      {text.repository}
                    </label>
                    <Button
                      type="button"
                      variant="ghost"
                      size="xs"
                      disabled={busy || loadingRepositories}
                      onClick={() => void loadRepositories(account.id)}
                    >
                      {text.refreshRepositories}
                    </Button>
                  </div>
                  <GitHubRepositoryPicker
                    id={repositoryId}
                    value={repository}
                    repositories={repositories}
                    disabled={busy || loadingRepositories}
                    onChange={setRepository}
                  />
                </>
              ) : loadingRepositories ? (
                <p role="status" className={hint}>
                  {text.loadingRepositories}
                </p>
              ) : (
                <div className="grid gap-2">
                  {repositories && (
                    <p role="status" className={hint}>
                      {text.noRepositories}
                    </p>
                  )}
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    className="w-fit"
                    disabled={busy}
                    onClick={() => void loadRepositories(account.id)}
                  >
                    {repositories
                      ? text.refreshRepositories
                      : text.loadRepositories}
                  </Button>
                </div>
              )}
              <p className={hint}>{githubAccess}</p>
            </div>
          ) : (
            <p className={hint}>{text.providerGrant[provider]}</p>
          )}
          <div className="flex flex-wrap items-center gap-2">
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
                disabled={busy || (github && !repoSelected)}
                onClick={() =>
                  void run({
                    action: "assign",
                    accountId: account.id,
                    repositoryId: github ? repository : null,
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
        <form
          className="grid min-w-0 gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            if (ownPrompt.needsConnectionCode) void finishGithub(ownPrompt.id);
            else if (!busy) void run({ action: "poll", flowId: ownPrompt.id });
          }}
        >
          {ownPrompt.needsConnectionCode ? (
            <label className="grid gap-1.5 text-nested font-medium">
              {text.officialConnectionCode}
              <Input
                value={connectionCode}
                onChange={(event) =>
                  setConnectionCode(event.currentTarget.value)
                }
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
          ) : (
            <div className="grid gap-1 rounded-md border border-sidebar-border bg-card/50 p-3">
              <p role="status" className="text-nested font-medium">
                {text.pending}
              </p>
              <p className={hint}>{text.redirectHint}</p>
            </div>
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
                setConnectionCode("");
                void run({ action: "cancel", flowId: ownPrompt.id });
              }}
            >
              {text.cancel}
            </Button>
          </div>
        </form>
      ) : (
        <div className="grid min-w-0 gap-3">
          {github && view && !officialAvailable ? (
            <div className="flex gap-2 rounded-md border border-sidebar-border bg-card/50 p-3">
              <InfoIcon
                aria-hidden="true"
                className="size-4 shrink-0 text-muted-foreground"
              />
              <div className="grid gap-1">
                <p className="text-nested font-medium">
                  {text.githubUnavailable}
                </p>
                <p className={hint}>{text.officialGitHubUnavailable}</p>
              </div>
            </div>
          ) : (
            <>
              {officialAvailable && (
                <p className={hint}>{text.officialGitHubGrant}</p>
              )}
              <Button
                type="button"
                size="sm"
                className="w-fit"
                disabled={busy || !view || !!prompt}
                onClick={() => {
                  setDisconnectResult(undefined);
                  void run({ action: "start", provider });
                }}
              >
                {github ? text.githubConnect : text.connect}{" "}
                <ArrowUpRightIcon />
              </Button>
            </>
          )}
          {prompt && <p className={hint}>{text.otherSignIn}</p>}
          {!github && !prompt && <p className={hint}>{text.tls}</p>}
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
        </div>
      )}
      {github && !confirmDisconnect && !ownPrompt && (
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
