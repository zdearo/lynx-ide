import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import {
  ArrowUpRightIcon,
  CopyIcon,
  GithubLogoIcon,
  WebhooksLogoIcon,
} from "@phosphor-icons/react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

type View = {
  id: string;
  relay: string;
  url: string;
  kind: "generic" | "github";
  repo: string;
  enabled: boolean;
  tested: boolean;
  recent: {
    id: number;
    at: number;
    kind: "test" | "received";
    runId: string | null;
  }[];
};
type Request =
  | { action: "list" }
  | {
      action: "create";
      relay: string;
      token: string;
      kind: View["kind"];
      repo: string;
    }
  | { action: "test" | "rotate" | "remove" | "refresh"; id: string }
  | { action: "setEnabled"; id: string; enabled: boolean };
type Result = { connections: View[]; signingSecret: string | null };
type Wire<T> =
  { status: "ok"; data: T } | { status: "error"; error: { message: string } };

async function ask(botId: string, request: Request): Promise<Result> {
  // The command contract is kept together here so the connection UI also works while the
  // comprehensive generated bindings are refreshed for the other inspector features.
  const result = await invoke<Result | Wire<Result>>("bots_connections", {
    botId,
    request,
  }).catch((error: unknown) => {
    if (
      error &&
      typeof error === "object" &&
      "message" in error &&
      typeof error.message === "string"
    ) {
      throw new Error(error.message);
    }
    throw new Error("Could not load bot connections.");
  });
  // Raw Tauri commands return the success value as-is, while the browser fixture may use the
  // wrapped IPC shape. Secret values are never put in application state outside the reveal card.
  if ("status" in result) {
    if (result.status === "error") throw new Error(result.error.message);
    return result.data;
  }
  return result;
}

const headerStyle = "px-3 py-3";
const titleStyle = "text-nested font-semibold";
const hintStyle = "text-meta leading-relaxed text-muted-foreground";

export function BotConnectionsPanel({ botId }: { botId: string }) {
  return <ConnectionWorkspace key={botId} botId={botId} />;
}

function ConnectionWorkspace({ botId }: { botId: string }) {
  const [connections, setConnections] = useState<View[]>();
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [kind, setKind] = useState<View["kind"] | null>(null);
  const [secret, setSecret] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<{
    action: "remove" | "rotate";
    id: string;
  }>();
  const [errorFor, setErrorFor] = useState<string>();
  const [selected, setSelected] = useState<string>();
  const current = connections?.find((item) => item.id === selected);
  const inFlight = useRef(false);
  const refreshEpoch = useRef(0);

  useEffect(() => {
    let active = true;
    let running = false;
    async function read() {
      if (running || inFlight.current) return;
      const epoch = refreshEpoch.current;
      running = true;
      try {
        const next = await ask(botId, { action: "list" });
        if (active && epoch === refreshEpoch.current)
          setConnections(next.connections);
      } catch (error) {
        if (active && epoch === refreshEpoch.current)
          setProblem(
            error instanceof Error
              ? error.message
              : "Could not load bot connections.",
          );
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

  async function run(request: Request) {
    if (inFlight.current) return;
    inFlight.current = true;
    refreshEpoch.current += 1;
    setBusy(true);
    setProblem("");
    setErrorFor("id" in request ? request.id : undefined);
    try {
      const result = await ask(botId, request);
      setConnections(result.connections);
      if (request.action === "create") {
        setKind(null);
        setSelected(result.connections.at(-1)?.id);
      }
      if (request.action === "remove") setSelected(undefined);
      if (result.signingSecret) setSecret(result.signingSecret);
      setConfirm(undefined);
    } catch (error) {
      setProblem(
        error instanceof Error
          ? error.message
          : "Could not update the connection.",
      );
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }

  function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!kind) return;
    const values = new FormData(event.currentTarget);
    void run({
      action: "create",
      relay: String(values.get("relay") ?? "").trim(),
      token: String(values.get("token") ?? "").trim(),
      kind,
      repo: String(values.get("repo") ?? "").trim(),
    });
  }

  return (
    <div
      className="h-full min-h-0 overflow-y-auto"
      aria-label="Bot connections"
      data-bot-connections
    >
      <section className={headerStyle}>
        <h3 className={titleStyle}>Connections</h3>
        <p className={hintStyle}>
          Choose what can reach this bot and which events land in Activity.
        </p>
      </section>
      <section
        className="grid gap-2 border-y border-sidebar-border p-3"
        aria-label="Add a connection"
      >
        {kind ? (
          <form className="grid gap-3" onSubmit={create}>
            <div>
              <h3 className={titleStyle}>
                {kind === "github"
                  ? "Connect GitHub"
                  : "Create a signed webhook"}
              </h3>
              <p className={hintStyle}>
                {kind === "github"
                  ? "Receive a notice when a GitHub Actions workflow completes with a failure in one repository."
                  : "Receive a notice when a service posts a signed JSON event."}
                {" The event will not run commands or change files."}
              </p>
            </div>
            <label className="grid gap-1 text-meta">
              Relay origin
              <Input
                name="relay"
                type="url"
                autoComplete="off"
                placeholder="https://relay.example.com"
                required
              />
            </label>
            <label className="grid gap-1 text-meta">
              Relay administrator key
              <Input
                name="token"
                type="password"
                autoComplete="off"
                required
                minLength={64}
                maxLength={64}
              />
              <span className={hintStyle}>
                Used to create the connection. Lynx does not keep this key.
              </span>
            </label>
            {kind === "github" && (
              <label className="grid gap-1 text-meta">
                GitHub repository
                <Input
                  name="repo"
                  autoComplete="off"
                  spellCheck={false}
                  placeholder="owner/repository"
                  required
                />
              </label>
            )}
            <div className="flex flex-wrap gap-2">
              <Button type="submit" size="sm" disabled={busy}>
                Create paused
              </Button>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={busy}
                onClick={() => setKind(null)}
              >
                Cancel
              </Button>
            </div>
          </form>
        ) : (
          <>
            <Button
              size="sm"
              variant="outline"
              className="justify-start"
              onClick={() => setKind("github")}
            >
              <GithubLogoIcon /> Connect GitHub
            </Button>
            <Button
              size="sm"
              variant="outline"
              className="justify-start"
              onClick={() => setKind("generic")}
            >
              <WebhooksLogoIcon /> Add signed webhook
            </Button>
          </>
        )}
        {!errorFor && problem && (
          <p className="text-meta text-destructive" role="alert">
            {problem}
          </p>
        )}
      </section>
      <section className={headerStyle} aria-label="Saved connections">
        {!connections ? (
          <p className={hintStyle}>Loading connections…</p>
        ) : connections.length === 0 ? (
          <p className={hintStyle}>
            No connections yet. A connection is paused until you test and enable
            it.
          </p>
        ) : (
          <div className="grid gap-2">
            {connections.map((item) => (
              <button
                type="button"
                className="flex items-center gap-2 rounded-md border border-sidebar-border px-2.5 py-2 text-left hover:bg-sidebar-accent aria-expanded:bg-sidebar-accent"
                key={item.id}
                disabled={busy}
                aria-expanded={selected === item.id}
                onClick={() => {
                  setSelected(selected === item.id ? undefined : item.id);
                  setSecret(null);
                  setConfirm(undefined);
                  setProblem("");
                }}
              >
                {item.kind === "github" ? (
                  <GithubLogoIcon size={16} />
                ) : (
                  <WebhooksLogoIcon size={16} />
                )}
                <div className="min-w-0 flex-1">
                  <p className="truncate text-nested font-medium">
                    {item.repo || "Signed webhook"}
                  </p>
                  <p className={hintStyle}>
                    {item.enabled
                      ? "Active"
                      : item.tested
                        ? "Paused"
                        : "Paused · test required"}
                  </p>
                </div>
              </button>
            ))}
          </div>
        )}
      </section>
      {current && (
        <section
          className="grid gap-3 border-t border-sidebar-border p-3"
          aria-label="Connection setup"
          data-bot-connection-setup
        >
          <div>
            <h3 className={titleStyle}>Connection setup</h3>
            <p className={hintStyle}>
              {current.kind === "github"
                ? "Install this webhook in this repository. Select application/json and Workflow runs, and paste the URL and secret below. Only failed runs from this repository reach this bot’s Activity. No GitHub login from Lynx is reused."
                : "Send JSON to the URL below with HMAC-SHA256 over the raw body in X-Hub-Signature-256."}
            </p>
          </div>
          {current.kind === "github" && (
            <GitHubLink repo={current.repo} page="settings" />
          )}
          <SecretCopy label="Webhook URL" value={current.url} />
          {secret && (
            <div className="grid gap-1.5 rounded-md border border-sidebar-border p-2.5">
              <SecretCopy label="Signing secret" value={secret} privateValue />
              <p className={hintStyle}>
                Shown once. Copy it to the sender, then hide it.
              </p>
              <Button
                size="sm"
                variant="ghost"
                className="w-fit"
                onClick={() => setSecret(null)}
              >
                Hide secret
              </Button>
            </div>
          )}
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => void run({ action: "test", id: current.id })}
            >
              Send test
            </Button>
            <Button
              size="sm"
              disabled={busy || (!current.enabled && !current.tested)}
              onClick={() =>
                void run({
                  action: "setEnabled",
                  id: current.id,
                  enabled: !current.enabled,
                })
              }
            >
              {current.enabled ? "Pause" : "Enable"}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={busy}
              onClick={() => void run({ action: "refresh", id: current.id })}
            >
              Refresh
            </Button>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="ghost"
              disabled={busy}
              onClick={() => setConfirm({ action: "rotate", id: current.id })}
            >
              Rotate secret
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={busy}
              onClick={() => setConfirm({ action: "remove", id: current.id })}
            >
              Remove connection
            </Button>
          </div>
          {confirm && (
            <div className="grid gap-2 rounded-md border border-sidebar-border p-2.5">
              <p className="text-meta">
                {confirm.action === "rotate"
                  ? "Rotate the signing secret? The existing secret will stop working and the connection will pause."
                  : "Remove this webhook and its delivery history from the relay?"}
              </p>
              <div className="flex gap-2">
                <Button
                  size="sm"
                  variant="destructive"
                  disabled={busy}
                  onClick={() => void run(confirm)}
                >
                  Confirm
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => setConfirm(undefined)}
                >
                  Cancel
                </Button>
              </div>
            </div>
          )}
          {errorFor && problem && (
            <p className="text-meta text-destructive" role="alert">
              {problem}
            </p>
          )}
          <div className="grid gap-1">
            <h3 className={titleStyle}>Recent deliveries</h3>
            {current.recent.length > 0 ? (
              <DeliveryList view={current} />
            ) : (
              <p className={hintStyle}>No deliveries yet.</p>
            )}
          </div>
        </section>
      )}
    </div>
  );
}

function SecretCopy({
  label,
  value,
  privateValue,
}: {
  label: string;
  value: string;
  privateValue?: boolean;
}) {
  const field = useId();
  async function copyValue() {
    try {
      await navigator.clipboard.writeText(value);
      toast.success("Copied");
    } catch {
      toast.error("Could not copy. Select the field to copy it manually.");
    }
  }
  return (
    <div className="grid gap-1 text-meta">
      <label htmlFor={field}>{label}</label>
      <span className="flex min-w-0 gap-2">
        <Input
          id={field}
          type={privateValue ? "password" : "text"}
          name={privateValue ? "webhook-secret" : "webhook-url"}
          value={value}
          onFocus={(event) => event.currentTarget.select()}
          readOnly
          className="min-w-0 font-mono"
        />
        <Button
          size="icon"
          variant="outline"
          aria-label={`Copy ${label.toLowerCase()}`}
          onClick={() => void copyValue()}
        >
          <CopyIcon />
        </Button>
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
  const label =
    page === "settings" ? "Open GitHub webhook settings" : "Open workflow run";
  return (
    <Button
      size="sm"
      variant="ghost"
      className="w-fit"
      onClick={() => {
        void unwrap(commands.openLink(url)).catch(() =>
          toast.error("Could not open GitHub."),
        );
      }}
    >
      {label} <ArrowUpRightIcon />
    </Button>
  );
}

function DeliveryList({
  view,
  notifyOnly,
}: {
  view: View;
  notifyOnly?: boolean;
}) {
  const deliveries = notifyOnly
    ? view.recent.filter((delivery) => delivery.kind === "received").slice(0, 4)
    : view.recent;
  return (
    <ul
      className="divide-y divide-sidebar-border"
      aria-label={view.repo || "Webhook deliveries"}
    >
      {deliveries.map((delivery) => (
        <li key={delivery.id} className="grid min-w-0 gap-0.5 py-1.5">
          <span className="text-nested">
            {delivery.kind === "test"
              ? "Test received"
              : view.kind === "github"
                ? "Workflow failed"
                : "Webhook received"}
            {delivery.kind !== "test" && view.repo ? ` · ${view.repo}` : ""}
          </span>
          <span className={hintStyle}>
            {delivery.kind !== "test" && delivery.runId
              ? `Run #${delivery.runId} · `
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
  const [receipts, setReceipts] = useState<View[]>([]);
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
      className="border-b border-sidebar-border px-3 py-3"
      aria-label="Connection activity"
      data-bot-connection-activity
    >
      <h3 className={titleStyle}>Connection activity</h3>
      {receipts.map((view) => (
        <DeliveryList view={view} key={view.id} notifyOnly />
      ))}
    </section>
  );
}
