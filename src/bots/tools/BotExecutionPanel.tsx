import {
  type ReactNode,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import {
  CheckCircleIcon,
  DesktopIcon,
  PlusIcon,
  ShieldCheckIcon,
  TimerIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";

import {
  commands,
  type ExecutionMode,
  type ExecutionSettings,
  type ExecutionTask,
  type RemoteHost,
} from "@/bindings";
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
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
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
  | { kind: "legacy" }
  | { kind: "host"; hostId: string; task: ExecutionTask | null };

type Snapshot = {
  botId: string;
  settings: ExecutionSettings;
  hosts: RemoteHost[];
  hostError: string | null;
};
type ExceptionChoice = {
  scope: "task" | "host";
  taskId: string;
  hostId: string;
};

const blankChoice: ExceptionChoice = { scope: "task", taskId: "", hostId: "" };

function worktreeLabel(path: string) {
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

function ActiveException({
  icon,
  name,
  identity,
  status,
  revokeLabel,
  disabled,
  onRevoke,
}: {
  icon: ReactNode;
  name: string;
  identity?: string;
  status: string;
  revokeLabel: string;
  disabled: boolean;
  onRevoke: () => void;
}) {
  return (
    <li className="flex min-w-0 items-center gap-2 px-2.5 py-1.5">
      <span
        aria-hidden="true"
        className="shrink-0 text-muted-foreground [&>svg]:size-4"
      >
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <p className="truncate text-ui font-medium" title={name}>
          {name}
        </p>
        {identity && (
          <p
            className="truncate text-meta text-muted-foreground"
            title={identity}
          >
            {identity}
          </p>
        )}
      </div>
      <span className="max-w-24 text-right text-meta text-muted-foreground sm:max-w-none">
        {status}
      </span>
      <Button
        aria-label={revokeLabel}
        disabled={disabled}
        variant="ghost"
        size="xs"
        onClick={onRevoke}
      >
        {text.revoke}
      </Button>
    </li>
  );
}

export function BotExecutionPanel({ botId }: { botId: string }) {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [confirmProblem, setConfirmProblem] = useState<string | null>(null);
  const [notice, setNotice] = useState("");
  const [checking, setChecking] = useState(false);
  const [changing, setChanging] = useState(false);
  const [pending, setPending] = useState<Change | null>(null);
  const [choice, setChoice] = useState<ExceptionChoice | null>(null);
  const requestId = useRef(0);
  const addButton = useRef<HTMLButtonElement>(null);
  const modeSelect = useRef<HTMLButtonElement>(null);
  const reviewButton = useRef<HTMLButtonElement>(null);
  const confirmationFocus = useRef<"review" | "add" | "mode">("review");
  const modeId = useId();
  const scopeId = useId();
  const editorId = useId();
  const selectId = useId();

  const reload = useCallback(
    async (isCurrent: () => boolean = () => true) => {
      const request = ++requestId.current;
      const [view, machines] = await Promise.allSettled([
        executionResult(commands.botsExecutionSettings(botId)),
        executionResult(commands.remoteHosts()),
      ]);
      if (request !== requestId.current || !isCurrent()) return;
      if (view.status === "fulfilled") {
        setSnapshot({
          botId,
          settings: view.value,
          hosts: machines.status === "fulfilled" ? machines.value : [],
          hostError:
            machines.status === "rejected"
              ? errorMessage(machines.reason)
              : null,
        });
        setProblem(null);
      } else {
        setSnapshot(null);
        setProblem(errorMessage(view.reason));
      }
      setChecking(false);
    },
    [botId],
  );

  useEffect(() => {
    let active = true;
    void Promise.resolve().then(() => {
      if (active) void reload(() => active);
    });
    return () => {
      active = false;
    };
  }, [reload]);

  function checkAgain() {
    setChecking(true);
    setProblem(null);
    void reload();
  }

  async function update(
    change: () => Promise<unknown>,
    options: { confirm?: boolean; notice?: string; focusAdd?: boolean } = {},
  ) {
    setChanging(true);
    setNotice("");
    setProblem(null);
    setConfirmProblem(null);
    try {
      await change();
      await reload();
      if (options.confirm) {
        confirmationFocus.current = pending?.kind === "host" ? "add" : "mode";
        setPending(null);
      }
      if (options.confirm || options.focusAdd) setChoice(null);
      setNotice(options.notice ?? "");
      if (options.focusAdd) {
        window.requestAnimationFrame(() => addButton.current?.focus());
      }
    } catch (error: unknown) {
      if (options.confirm) setConfirmProblem(errorMessage(error));
      else {
        setProblem(errorMessage(error));
        // The selected task may no longer be pending. Preserve the error, but
        // refresh the eligible tasks the next time the owner opens the picker.
      }
    } finally {
      setChanging(false);
    }
  }

  const current = snapshot?.botId === botId ? snapshot : null;
  const settings = current?.settings;
  const busy = changing || checking;

  if (!settings) {
    return (
      <section
        aria-label={text.title}
        className="grid gap-2 py-2 text-meta text-muted-foreground"
      >
        <p role={problem ? "alert" : "status"}>{problem ?? text.load}</p>
        {problem && (
          <Button
            size="sm"
            variant="outline"
            className="justify-self-start"
            onClick={checkAgain}
          >
            {text.retry}
          </Button>
        )}
      </section>
    );
  }

  const hostName = (id: string) =>
    id === "local"
      ? text.local
      : (current.hosts.find((item) => item.id === id)?.label ?? id);

  const hostIdentity = (id: string) =>
    text.hostIdentity(
      hostName(id),
      current.hosts.find((item) => item.id === id)?.alias,
    );

  const persistentHosts = new Set(settings.alwaysHosts);
  const oneTask = settings.tasks.filter((task) => task.accessGranted);
  const eligibleTasks = settings.tasks.filter(
    (task) => !task.accessGranted && !persistentHosts.has(task.hostId),
  );
  const eligibleHosts = [
    "local",
    ...current.hosts.map((host) => host.id),
  ].filter((id) => !persistentHosts.has(id));
  const selectedTask = eligibleTasks.find((task) => task.id === choice?.taskId);
  const selectedHost = eligibleHosts.find((id) => id === choice?.hostId);
  const worktreeMode = settings.mode === "worktree";
  const isolationUnavailable = settings.isolationError !== null;
  const exceptionCount = settings.alwaysHosts.length + oneTask.length;

  function chooseMode(mode: ExecutionMode) {
    if (mode === "worktree" && settings?.mode !== "worktree")
      void update(() =>
        executionResult(commands.botsExecutionSetMode(botId, "worktree")),
      );
    else if (mode === "legacy" && settings?.mode !== "legacy") {
      confirmationFocus.current = "mode";
      setConfirmProblem(null);
      setPending({ kind: "legacy" });
    }
  }

  function reviewAccess() {
    if (choice?.scope === "task" && selectedTask) {
      confirmationFocus.current = "review";
      setConfirmProblem(null);
      setPending({
        kind: "host",
        hostId: selectedTask.hostId,
        task: selectedTask,
      });
    } else if (choice?.scope === "host" && selectedHost) {
      confirmationFocus.current = "review";
      setConfirmProblem(null);
      setPending({ kind: "host", hostId: selectedHost, task: null });
    }
  }

  function confirmAccess() {
    if (!pending) return;
    if (pending.kind === "legacy") {
      void update(
        () => executionResult(commands.botsExecutionSetMode(botId, "legacy")),
        { confirm: true },
      );
    } else {
      void update(
        () =>
          executionResult(
            commands.botsExecutionHostGrant(
              botId,
              pending.hostId,
              pending.task ? "allowTask" : "allow",
              pending.task?.id ?? null,
            ),
          ),
        { confirm: true, notice: text.granted },
      );
    }
  }

  function revoke(host: string, task: ExecutionTask | null = null) {
    void update(
      () =>
        executionResult(
          commands.botsExecutionHostGrant(
            botId,
            host,
            task ? "revokeTask" : "revoke",
            task?.id ?? null,
          ),
        ),
      { notice: text.revoked, focusAdd: true },
    );
  }

  return (
    <section aria-label={text.title} className="grid min-w-0 gap-4 py-2">
      <div className="min-w-0 rounded-md border border-sidebar-border">
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-2 px-2.5 py-2">
          <div className="flex min-w-0 max-w-full items-start gap-2">
            <ShieldCheckIcon
              aria-hidden="true"
              className="mt-0.5 size-4 shrink-0 text-muted-foreground"
            />
            <div className="min-w-0">
              <label htmlFor={modeId} className="text-ui font-medium">
                {text.mode}
              </label>
              <p className="text-meta text-muted-foreground">
                {worktreeMode ? text.worktreeHint : text.legacyHint}
              </p>
            </div>
          </div>
          <Select
            value={settings.mode}
            onValueChange={chooseMode}
            disabled={busy}
          >
            <SelectTrigger
              ref={modeSelect}
              id={modeId}
              size="sm"
              className="ml-auto text-ui"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper">
              <SelectItem value="worktree">{text.worktree}</SelectItem>
              <SelectItem value="legacy">{text.legacy}</SelectItem>
            </SelectContent>
          </Select>
        </div>
        {worktreeMode && (
          <div className="grid gap-1 border-t border-sidebar-border px-2.5 py-2">
            <details className="group/diagnostics">
              <summary className="flex min-w-0 cursor-pointer list-none items-center gap-2 rounded-sm text-meta [&::-webkit-details-marker]:hidden focus-visible:outline-2 focus-visible:outline-ring">
                {isolationUnavailable ? (
                  <WarningCircleIcon
                    aria-hidden="true"
                    className="size-4 shrink-0 text-amber-700 dark:text-amber-400"
                  />
                ) : (
                  <CheckCircleIcon
                    aria-hidden="true"
                    className="size-4 shrink-0 text-muted-foreground"
                  />
                )}
                <span className="min-w-0 flex-1">
                  {isolationUnavailable
                    ? text.isolationUnavailable
                    : text.isolationReady}
                </span>
                <span className="shrink-0 text-muted-foreground underline-offset-2 group-hover/diagnostics:underline">
                  {text.details}
                </span>
              </summary>
              <div className="mt-2 grid gap-2 pl-6 text-meta text-muted-foreground">
                {settings.isolationError && (
                  <p className="break-words">{settings.isolationError}</p>
                )}
                <p>{text.isolationHelp}</p>
                <Button
                  variant="outline"
                  size="xs"
                  className="justify-self-start"
                  disabled={busy}
                  onClick={checkAgain}
                >
                  {checking ? text.checking : text.refresh}
                </Button>
              </div>
            </details>
          </div>
        )}
      </div>
      {problem && (
        <p role="alert" className="text-meta text-destructive">
          {problem}
        </p>
      )}
      <span role="status" className="sr-only">
        {notice}
      </span>
      {worktreeMode && (
        <section aria-label={text.exceptions} className="grid min-w-0 gap-2">
          <header className="flex min-w-0 items-center gap-2">
            <h4 className="text-ui font-medium">{text.exceptions}</h4>
            {exceptionCount > 0 && (
              <span className="text-meta tabular-nums text-muted-foreground">
                {exceptionCount}
              </span>
            )}
            <Button
              ref={addButton}
              type="button"
              variant="outline"
              size="xs"
              className="ml-auto"
              aria-expanded={choice !== null}
              aria-controls={choice ? editorId : undefined}
              disabled={busy}
              onClick={() => {
                if (choice) setChoice(null);
                else {
                  setChoice(blankChoice);
                  checkAgain();
                }
              }}
            >
              <PlusIcon aria-hidden="true" />
              {text.add}
            </Button>
          </header>

          {exceptionCount === 0 ? (
            <p className="text-meta text-muted-foreground">{text.noGrants}</p>
          ) : (
            <>
              <ul className="divide-y divide-sidebar-border rounded-md border border-sidebar-border">
                {settings.alwaysHosts.map((host) => (
                  <ActiveException
                    key={`host:${host}`}
                    icon={<DesktopIcon />}
                    name={hostName(host)}
                    identity={
                      hostIdentity(host) === hostName(host)
                        ? undefined
                        : hostIdentity(host)
                    }
                    status={text.alwaysStatus}
                    revokeLabel={text.revokeHostLabel(hostIdentity(host))}
                    disabled={busy}
                    onRevoke={() => revoke(host)}
                  />
                ))}
                {oneTask.map((task) => (
                  <ActiveException
                    key={`task:${task.id}`}
                    icon={<TimerIcon />}
                    name={task.title}
                    identity={`${hostIdentity(task.hostId)} · ${task.worktree}`}
                    status={text.oneTaskStatus}
                    revokeLabel={text.revokeTaskLabel(
                      task.title,
                      hostIdentity(task.hostId),
                    )}
                    disabled={busy}
                    onRevoke={() => revoke(task.hostId, task)}
                  />
                ))}
              </ul>
              <p className="text-meta text-muted-foreground">
                {text.revokeHint}
              </p>
              {oneTask.some((task) => persistentHosts.has(task.hostId)) && (
                <p className="text-meta text-muted-foreground">
                  {text.revokeAllOnHostHint}
                </p>
              )}
            </>
          )}

          {choice && (
            <div
              id={editorId}
              className="grid min-w-0 gap-2 rounded-md border border-sidebar-border px-2.5 py-2.5"
            >
              <fieldset disabled={busy} className="grid min-w-0 gap-1.5">
                <legend className="sr-only">{text.scope}</legend>
                <div className="flex min-w-0 flex-wrap gap-1">
                  {(["task", "host"] as const).map((scope) => (
                    <label
                      key={scope}
                      className={cn(
                        "inline-flex min-h-6 cursor-pointer items-center gap-1.5 rounded-md border border-input px-2 text-meta focus-within:ring-2 focus-within:ring-ring",
                        choice.scope === scope
                          ? "bg-sidebar-accent text-sidebar-accent-foreground"
                          : "text-muted-foreground hover:bg-sidebar-accent/50",
                      )}
                    >
                      <input
                        className="sr-only"
                        type="radio"
                        name={scopeId}
                        value={scope}
                        checked={choice.scope === scope}
                        onChange={() => setChoice({ ...choice, scope })}
                      />
                      {scope === "task" ? text.oneTask : text.always}
                    </label>
                  ))}
                </div>
              </fieldset>
              {checking ? (
                <p role="status" className="text-meta text-muted-foreground">
                  {text.checking}
                </p>
              ) : choice.scope === "task" ? (
                eligibleTasks.length ? (
                  <div className="grid min-w-0 gap-1">
                    <label
                      htmlFor={selectId}
                      className="text-meta text-muted-foreground"
                    >
                      {text.task}
                    </label>
                    <Select
                      value={selectedTask?.id ?? ""}
                      disabled={busy}
                      onValueChange={(taskId) =>
                        setChoice({ ...choice, taskId })
                      }
                    >
                      <SelectTrigger
                        id={selectId}
                        size="sm"
                        className="w-full text-ui"
                      >
                        <SelectValue placeholder={text.taskChoice} />
                      </SelectTrigger>
                      <SelectContent position="popper" align="start">
                        {eligibleTasks.map((task) => (
                          <SelectItem
                            key={task.id}
                            value={task.id}
                            title={`${hostIdentity(task.hostId)} · ${task.worktree}`}
                            className="whitespace-normal break-words"
                          >
                            {`${task.title} · ${hostIdentity(task.hostId)} · ${worktreeLabel(task.worktree)}`}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </div>
                ) : (
                  <p className="text-meta text-muted-foreground">
                    {text.noTasks}
                  </p>
                )
              ) : (
                <div className="grid min-w-0 gap-1">
                  {current.hostError && (
                    <p
                      role="status"
                      title={current.hostError}
                      className="text-meta text-muted-foreground"
                    >
                      {text.hostLoadError}{" "}
                      <Button
                        variant="ghost"
                        size="xs"
                        onClick={checkAgain}
                        disabled={busy}
                      >
                        {text.retry}
                      </Button>
                    </p>
                  )}
                  {eligibleHosts.length ? (
                    <>
                      <label
                        htmlFor={selectId}
                        className="text-meta text-muted-foreground"
                      >
                        {text.host}
                      </label>
                      <Select
                        value={selectedHost ?? ""}
                        disabled={busy}
                        onValueChange={(hostId) =>
                          setChoice({ ...choice, hostId })
                        }
                      >
                        <SelectTrigger
                          id={selectId}
                          size="sm"
                          className="w-full text-ui"
                        >
                          <SelectValue placeholder={text.hostChoice} />
                        </SelectTrigger>
                        <SelectContent position="popper" align="start">
                          {eligibleHosts.map((id) => (
                            <SelectItem key={id} value={id}>
                              {hostIdentity(id)}
                            </SelectItem>
                          ))}
                        </SelectContent>
                      </Select>
                    </>
                  ) : (
                    !current.hostError && (
                      <p className="text-meta text-muted-foreground">
                        {text.noHosts}
                      </p>
                    )
                  )}
                </div>
              )}
              <div className="flex flex-wrap justify-end gap-1.5">
                <Button
                  size="xs"
                  variant="ghost"
                  disabled={changing}
                  onClick={() => {
                    setChoice(null);
                    addButton.current?.focus();
                  }}
                >
                  {text.cancel}
                </Button>
                <Button
                  ref={reviewButton}
                  size="xs"
                  disabled={
                    busy ||
                    (choice.scope === "task" ? !selectedTask : !selectedHost)
                  }
                  onClick={reviewAccess}
                >
                  {text.review}
                </Button>
              </div>
            </div>
          )}
        </section>
      )}
      <AlertDialog
        open={pending !== null}
        onOpenChange={(open) => {
          if (!open && !changing) setPending(null);
        }}
      >
        <AlertDialogContent
          onCloseAutoFocus={(event) => {
            const target =
              confirmationFocus.current === "mode"
                ? modeSelect.current
                : confirmationFocus.current === "add"
                  ? addButton.current
                  : reviewButton.current;
            if (target) {
              event.preventDefault();
              target.focus();
            }
          }}
        >
          <AlertDialogHeader>
            <AlertDialogTitle>
              {pending?.kind === "legacy"
                ? text.legacyConfirmTitle
                : text.confirmation}
            </AlertDialogTitle>
            <AlertDialogDescription className="min-w-0 break-words">
              {pending?.kind === "legacy"
                ? text.legacyConfirm
                : pending && (
                    <>
                      <strong className="block text-foreground">
                        {hostIdentity(pending.hostId)}
                      </strong>
                      {pending.task && (
                        <span className="mb-2 block text-meta">
                          {pending.task.title}
                          <br />
                          {pending.task.worktree}
                        </span>
                      )}
                      {text.hostConfirm}{" "}
                      {pending.task ? text.oneTaskConfirm : text.alwaysConfirm}
                    </>
                  )}
            </AlertDialogDescription>
          </AlertDialogHeader>
          {confirmProblem && (
            <p role="alert" className="text-meta text-destructive">
              {confirmProblem}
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
                confirmAccess();
              }}
            >
              {pending?.kind === "legacy" ? text.legacyApply : text.confirm}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </section>
  );
}
