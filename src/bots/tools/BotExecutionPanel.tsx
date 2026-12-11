import { useCallback, useEffect, useState } from "react";
import {
  commands,
  type ExecutionMode,
  type ExecutionSettings,
  type RemoteHost,
} from "@/bindings";
import { Button } from "@/components/ui/button";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { errorMessage } from "@/lib/error-message";
import { botExecutionCopy as text } from "@/ui-copy/bot-execution";

async function executionResult<T>(
  request: Promise<
    { status: "ok"; data: T } | { status: "error"; error: string }
  >,
): Promise<T> {
  const result = await request;
  if (result.status === "ok") return result.data;
  throw new Error(result.error);
}

type Change =
  | { kind: "mode"; mode: ExecutionMode }
  | { kind: "host"; hostId: string; taskId: string | null };

export function BotExecutionPanel({ botId }: { botId: string }) {
  const [settings, setSettings] = useState<ExecutionSettings | null>(null);
  const [hosts, setHosts] = useState<RemoteHost[]>([]);
  const [host, setHost] = useState("local");
  const [problem, setProblem] = useState<string | null>(null);
  const [changing, setChanging] = useState(false);
  const [pending, setPending] = useState<Change | null>(null);
  const [refresh, setRefresh] = useState(0);

  useEffect(() => {
    let active = true;
    Promise.all([
      executionResult(commands.botsExecutionSettings(botId)),
      executionResult(commands.remoteHosts()),
    ])
      .then(([view, machines]) => {
        if (!active) return;
        setSettings(view);
        setHosts(machines);
        setProblem(null);
      })
      .catch((error: unknown) => {
        if (active) setProblem(errorMessage(error));
      });
    return () => {
      active = false;
    };
  }, [botId, refresh]);

  const update = useCallback(async (change: () => Promise<unknown>) => {
    setChanging(true);
    setProblem(null);
    try {
      await change();
      setPending(null);
      setRefresh((counter) => counter + 1);
    } catch (error: unknown) {
      setProblem(errorMessage(error));
    } finally {
      setChanging(false);
    }
  }, []);

  const hostName = (id: string) =>
    id === "local"
      ? text.local
      : (hosts.find((item) => item.id === id)?.label ?? id);

  async function commit(change: Change) {
    await update(() =>
      change.kind === "mode"
        ? executionResult(commands.botsExecutionSetMode(botId, change.mode))
        : executionResult(
            commands.botsExecutionHostGrant(
              botId,
              change.hostId,
              change.taskId === null ? "allow" : "allowTask",
              change.taskId,
            ),
          ),
    );
  }

  if (!settings) {
    return (
      <div className="grid gap-2 px-3 py-2 text-meta text-muted-foreground">
        <p role={problem ? "alert" : "status"}>{problem ?? text.load}</p>
        {problem && (
          <Button
            size="sm"
            variant="outline"
            onClick={() => setRefresh((n) => n + 1)}
          >
            {text.retry}
          </Button>
        )}
      </div>
    );
  }
  return (
    <section aria-label={text.title} className="grid min-w-0 gap-4 px-3 py-3">
      <header className="grid gap-1">
        <h3 className="text-ui font-medium">{text.title}</h3>
        <p className="text-meta text-muted-foreground">{text.hint}</p>
      </header>
      <div
        role="group"
        aria-label={text.title}
        className="grid grid-cols-2 gap-1"
      >
        <Button
          size="sm"
          variant={settings.mode === "worktree" ? "secondary" : "outline"}
          aria-pressed={settings.mode === "worktree"}
          disabled={changing}
          onClick={() => {
            if (settings.mode !== "worktree")
              void commit({ kind: "mode", mode: "worktree" });
          }}
        >
          {text.worktree}
        </Button>
        <Button
          size="sm"
          variant={settings.mode === "legacy" ? "secondary" : "outline"}
          aria-pressed={settings.mode === "legacy"}
          disabled={changing}
          onClick={() => {
            if (settings.mode !== "legacy")
              setPending({ kind: "mode", mode: "legacy" });
          }}
        >
          {text.legacy}
        </Button>
      </div>
      {problem && (
        <p role="alert" className="text-meta text-destructive">
          {problem}
        </p>
      )}
      {settings.mode === "legacy" ? (
        <p className="text-meta text-muted-foreground">{text.legacyHint}</p>
      ) : (
        <>
          <div className="grid gap-1.5 rounded-md border border-border px-3 py-2 text-meta">
            <p>{text.worktreeHint}</p>
            <p className="text-muted-foreground">
              {settings.isolationError ?? text.isolationReady}
            </p>
            <p className="text-muted-foreground">{text.unsupported}</p>
            <Button
              variant="ghost"
              size="sm"
              className="justify-self-start"
              onClick={() => setRefresh((n) => n + 1)}
            >
              {text.refresh}
            </Button>
          </div>
          <div className="grid gap-2">
            <h4 className="text-ui font-medium">{text.exceptions}</h4>
            <p className="text-meta text-muted-foreground">
              {text.exceptionsHint}
            </p>
            {settings.alwaysHosts.length === 0 ? (
              <p className="text-meta text-muted-foreground">{text.noGrants}</p>
            ) : (
              <ul className="grid gap-2">
                {settings.alwaysHosts.map((id) => (
                  <li
                    key={id}
                    className="flex min-w-0 items-center justify-between gap-2"
                  >
                    <span className="truncate text-ui">{hostName(id)}</span>
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={changing}
                      onClick={() => {
                        void update(() =>
                          executionResult(
                            commands.botsExecutionHostGrant(
                              botId,
                              id,
                              "revoke",
                              null,
                            ),
                          ),
                        );
                      }}
                    >
                      {text.revoke}
                    </Button>
                  </li>
                ))}
              </ul>
            )}
            <div className="grid gap-1 text-meta">
              <span>{text.host}</span>
              <Select value={host} onValueChange={setHost}>
                <SelectTrigger className="w-full" aria-label={text.host}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="local">{text.local}</SelectItem>
                  {hosts.map((item) => (
                    <SelectItem key={item.id} value={item.id}>
                      {item.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <Button
              size="sm"
              variant="outline"
              disabled={changing || settings.alwaysHosts.includes(host)}
              onClick={() =>
                setPending({ kind: "host", hostId: host, taskId: null })
              }
            >
              {text.always}
            </Button>
            <p className="text-meta text-muted-foreground">{text.revokeHint}</p>
          </div>
          <div className="grid gap-2 border-t border-border pt-3">
            <h4 className="text-ui font-medium">{text.tasks}</h4>
            {settings.tasks.length === 0 ? (
              <p className="text-meta text-muted-foreground">{text.noTasks}</p>
            ) : (
              <ul className="grid gap-2">
                {settings.tasks.map((task) => (
                  <li
                    key={task.id}
                    className="grid min-w-0 gap-1 rounded-md border border-border px-2 py-2"
                  >
                    <span className="line-clamp-2 text-ui">{task.title}</span>
                    <span
                      className="truncate text-meta text-muted-foreground"
                      title={task.worktree}
                    >
                      {hostName(task.hostId)} ·{" "}
                      {task.worktree.split(/[\\/]/).filter(Boolean).at(-1) ??
                        task.worktree}
                    </span>
                    <Button
                      size="sm"
                      variant="outline"
                      disabled={
                        changing || settings.alwaysHosts.includes(task.hostId)
                      }
                      onClick={() => {
                        if (task.accessGranted) {
                          void update(() =>
                            executionResult(
                              commands.botsExecutionHostGrant(
                                botId,
                                task.hostId,
                                "revokeTask",
                                task.id,
                              ),
                            ),
                          );
                        } else
                          setPending({
                            kind: "host",
                            hostId: task.hostId,
                            taskId: task.id,
                          });
                      }}
                    >
                      {task.accessGranted ? text.allowedOnce : text.once}
                    </Button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </>
      )}
      <AlertDialog
        open={pending !== null}
        onOpenChange={(open) => {
          if (!open && !changing) setPending(null);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{text.confirmation}</AlertDialogTitle>
            <AlertDialogDescription>
              {pending?.kind === "mode" ? (
                text.compatibilityConfirm
              ) : (
                <>
                  <strong>{pending ? hostName(pending.hostId) : ""}.</strong>{" "}
                  {text.hostConfirm}{" "}
                  {pending?.taskId ? text.oneTaskConfirm : ""}
                </>
              )}
            </AlertDialogDescription>
          </AlertDialogHeader>
          {problem && (
            <p role="alert" className="text-meta text-destructive">
              {problem}
            </p>
          )}
          <AlertDialogFooter>
            <AlertDialogCancel disabled={changing}>
              {text.cancel}
            </AlertDialogCancel>
            <AlertDialogAction
              disabled={changing}
              onClick={(event) => {
                event.preventDefault();
                if (pending) void commit(pending);
              }}
            >
              {text.confirm}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </section>
  );
}
