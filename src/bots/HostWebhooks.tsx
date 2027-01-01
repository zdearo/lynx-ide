import { useEffect, useState, type FormEvent } from "react";

import {
  commands,
  type ConnectionAction,
  type ConnectionView,
} from "@/bindings";
import { SecretCopy } from "@/bots/connections/SecretCopy";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";
import { botTriggers } from "@/ui-copy/bot-triggers";

const hint = "text-meta leading-relaxed text-muted-foreground";

/** The webhooks a host's bot receives its events on; the host has no connected accounts. */
export function HostWebhooks({ botId }: { botId: string }) {
  const text = copy.bots.connections;
  const [rows, setRows] = useState<ConnectionView[]>([]);
  const [repo, setRepo] = useState("");
  const [secret, setSecret] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");

  useEffect(() => {
    let live = true;
    void unwrap(commands.botsConnections(botId, { action: "list" })).then(
      (next) => live && setRows(next.connections),
      (error: unknown) => live && setProblem(errorMessage(error)),
    );
    return () => {
      live = false;
    };
  }, [botId]);

  async function run(request: ConnectionAction) {
    setBusy(true);
    setProblem("");
    try {
      const next = await unwrap(commands.botsConnections(botId, request));
      setRows(next.connections);
      if (next.signingSecret) setSecret(next.signingSecret);
    } catch (error) {
      setProblem(errorMessage(error) || text.updateError);
    } finally {
      setBusy(false);
    }
  }

  function create(kind: "githubEvents" | "generic") {
    void run({
      action: "create",
      kind,
      repo: kind === "githubEvents" ? repo.trim() : "",
      repositoryId: "",
      publicOrigin: "",
    });
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    if (repo.trim()) create("githubEvents");
  }

  return (
    <section className="grid min-w-0 gap-2" aria-label={text.host.title}>
      <h3 className="text-ui font-medium">{text.host.title}</h3>
      <p className={hint}>{text.host.hint}</p>
      {rows.map((row) => (
        <div
          key={row.id}
          className="grid min-w-0 gap-1.5 rounded-lg bg-muted/40 p-2.5"
        >
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <span className="min-w-0 flex-1 truncate text-nested font-medium">
              {row.kind === "githubEvents"
                ? botTriggers.githubEvents.name(row.repo)
                : text.generic}
            </span>
            <span className={hint}>
              {
                text.status[
                  row.enabled ? "active" : row.tested ? "paused" : "needsTest"
                ]
              }
            </span>
            <Button
              size="xs"
              variant="outline"
              disabled={busy}
              onClick={() =>
                void run(
                  row.tested
                    ? {
                        action: "setEnabled",
                        id: row.id,
                        enabled: !row.enabled,
                      }
                    : { action: "test", id: row.id },
                )
              }
            >
              {!row.tested ? text.test : row.enabled ? text.pause : text.enable}
            </Button>
            <Button
              size="xs"
              variant="ghost"
              disabled={busy}
              onClick={() => void run({ action: "remove", id: row.id })}
            >
              {text.remove}
            </Button>
          </div>
          {row.localUrl && (
            <SecretCopy
              label={text.localUrl}
              copyLabel={text.copyLocalUrl}
              value={row.localUrl}
            />
          )}
        </div>
      ))}
      {secret && (
        <div className="grid min-w-0 gap-1.5">
          <SecretCopy
            label={text.secret}
            copyLabel={text.copySecret}
            value={secret}
            privateValue
          />
          <p className={hint}>{text.secretHint}</p>
        </div>
      )}
      <form className="flex min-w-0 flex-wrap gap-2" onSubmit={submit}>
        <Input
          className="min-w-40 flex-1"
          aria-label={text.host.repository}
          placeholder={text.host.repository}
          autoComplete="off"
          spellCheck={false}
          value={repo}
          onChange={(event) => setRepo(event.target.value)}
        />
        <Button type="submit" variant="outline" disabled={busy || !repo.trim()}>
          {text.host.addGitHub}
        </Button>
        <Button
          type="button"
          variant="outline"
          disabled={busy}
          onClick={() => create("generic")}
        >
          {text.host.addGeneric}
        </Button>
      </form>
      {problem && (
        <p role="alert" className="text-meta text-destructive">
          {problem}
        </p>
      )}
    </section>
  );
}
