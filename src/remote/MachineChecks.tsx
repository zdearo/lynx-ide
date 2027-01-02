import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  CheckCircleIcon,
  CircleIcon,
  CircleNotchIcon,
} from "@phosphor-icons/react";

import { commands, type MachineCheck, type MachineTask } from "@/bindings";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/error-message";
import { MachineProblem } from "@/remote/MachineProblem";
import { PrepareHostDialog } from "@/remote/RemoteForms";
import { unwrapRemote } from "@/remote/remote-result";
import {
  attachRemoteShell,
  connectRemoteMachineShell,
  forgetRemoteShell,
  remoteSetupShellId,
} from "@/remote/remote-terminal";
import { machineCopy as copy } from "@/ui-copy/machines";

const gib = (mib: number) => `${(mib / 1024).toFixed(1)} GB`;

/** One line per thing a machine needs: Ready, or the button that solves it. */
export function MachineChecks({
  alias,
  onCheck,
}: {
  alias: string;
  onCheck?: (check: MachineCheck | undefined) => void;
}) {
  const [check, setCheck] = useState<MachineCheck>();
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(true);
  const [task, setTask] = useState<MachineTask>();
  const [preparing, setPreparing] = useState(false);
  const report = useRef(onCheck);
  const generation = useRef(0);
  useEffect(() => {
    report.current = onCheck;
  });

  const run = useCallback(
    async (before?: () => Promise<unknown>) => {
      const mine = ++generation.current;
      setBusy(true);
      setError(undefined);
      try {
        await before?.();
        const next = await unwrapRemote(commands.remoteMachineCheck(alias));
        if (mine !== generation.current) return;
        setCheck(next);
        report.current?.(next);
      } catch (failure) {
        if (mine !== generation.current) return;
        setError(errorMessage(failure));
        report.current?.(undefined);
      } finally {
        if (mine === generation.current) setBusy(false);
      }
    },
    [alias],
  );
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void run();
    return () => {
      generation.current += 1;
    };
  }, [run]);

  const tools = check?.tools;

  return (
    <div className="grid min-w-0 gap-2" aria-busy={busy}>
      {error && (
        <MachineProblem alias={alias} status="check failed" message={error} />
      )}
      {busy && !check && !error && (
        <p className="flex min-h-7 items-center gap-2 text-ui text-muted-foreground">
          <CircleNotchIcon
            aria-hidden="true"
            className="motion-safe:animate-spin"
          />
          {copy.checkingHost}
        </p>
      )}
      {check && check.ssh !== "ready" && (
        <MachineProblem
          alias={alias}
          status={check.ssh}
          message={
            check.ssh === "unknownHost"
              ? copy.ssh.unknownHost
              : check.ssh === "noKey"
                ? copy.ssh.noKey
                : check.ssh === "changedKey"
                  ? copy.ssh.changedKey
                  : copy.ssh.unreachable
          }
          detail={check.fingerprint ?? check.detail}
        >
          {check.ssh === "unknownHost" && check.fingerprint && (
            <Action
              label={copy.ssh.trust}
              disabled={busy}
              onClick={() => {
                const fingerprint = check.fingerprint!;
                void run(() =>
                  unwrapRemote(commands.remoteMachineTrust(alias, fingerprint)),
                );
              }}
            />
          )}
          {check.ssh === "noKey" && (
            <Action
              label={copy.ssh.copyKey}
              disabled={busy}
              onClick={() => setTask({ kind: "copyKey" })}
            />
          )}
        </MachineProblem>
      )}
      {check?.ssh === "ready" && tools && (
        <ul className="grid gap-0.5">
          <Line name={copy.ssh.title} ready />
          <Line name={copy.git} ready={tools.git === "ready"}>
            <Action
              label={copy.install}
              disabled={busy}
              onClick={() => setPreparing(true)}
            />
          </Line>
          <Line name={copy.gh} ready={tools.gh === "ready" && check.ghSignedIn}>
            {tools.gh === "ready" ? (
              <Action
                label={copy.signIn}
                disabled={busy}
                onClick={() => setTask({ kind: "signInGithub" })}
              />
            ) : (
              <Action
                label={copy.install}
                disabled={busy}
                onClick={() => setPreparing(true)}
              />
            )}
          </Line>
          {check.agents.map(({ agent, installed, signedIn }) => (
            <Line
              key={agent}
              name={copy.agents[agent]}
              ready={installed && signedIn}
              note={installed ? copy.signedOut : copy.notInstalled}
            >
              {installed ? (
                <Action
                  label={copy.signIn}
                  disabled={busy}
                  onClick={() => setTask({ kind: "signIn", agent })}
                />
              ) : (
                <Action
                  label={copy.install}
                  disabled={busy}
                  onClick={() => setTask({ kind: "install", agent })}
                />
              )}
            </Line>
          ))}
          {check.health && (
            <>
              <Line
                name={copy.disk}
                ready
                value={copy.free(
                  gib(check.health.diskFreeMib),
                  gib(check.health.diskMib),
                )}
              />
              <Line
                name={copy.memory}
                ready
                value={copy.free(
                  gib(check.health.memoryFreeMib),
                  gib(check.health.memoryMib),
                )}
              />
              {check.health.serverOutdated && (
                <Line name={copy.server} ready={false}>
                  <span>{copy.serverOutdated}</span>
                </Line>
              )}
            </>
          )}
        </ul>
      )}
      {task && (
        <TaskTerminal
          alias={alias}
          task={task}
          onClose={() => {
            setTask(undefined);
            void run();
          }}
        />
      )}
      <div className="flex items-center gap-2">
        <Button
          size="xs"
          variant="ghost"
          disabled={busy}
          onClick={() => void run()}
        >
          {busy ? copy.checking : copy.checkAgain}
        </Button>
      </div>
      <PrepareHostDialog
        alias={alias}
        control={{
          open: preparing,
          onOpenChange: (open) => {
            setPreparing(open);
            if (!open) void run();
          },
          onCloseAutoFocus: () => {},
        }}
        onReady={async () => {
          setPreparing(false);
          void run();
        }}
      />
    </div>
  );
}

function Action({
  label,
  disabled,
  onClick,
}: {
  label: string;
  disabled: boolean;
  onClick: () => void;
}) {
  return (
    <Button size="xs" variant="outline" disabled={disabled} onClick={onClick}>
      {label}
    </Button>
  );
}

function Line({
  name,
  ready,
  note,
  value = copy.ready,
  children,
}: {
  name: string;
  ready: boolean;
  note?: string;
  /** What a ready line says. */
  value?: string;
  /** What solves it; shown only while it is not ready. */
  children?: ReactNode;
}) {
  const Icon = ready ? CheckCircleIcon : CircleIcon;
  return (
    <li className="flex min-h-7 items-center gap-2 text-ui">
      <Icon
        aria-hidden="true"
        weight={ready ? "fill" : "regular"}
        className={ready ? "text-live" : "text-muted-foreground"}
      />
      <span className="min-w-0 flex-1 truncate">{name}</span>
      {ready ? (
        <span className="text-meta text-muted-foreground">{value}</span>
      ) : (
        <span className="flex items-center gap-2 text-meta text-muted-foreground">
          {note}
          {children}
        </span>
      )}
    </li>
  );
}

function TaskTerminal({
  alias,
  task,
  onClose,
}: {
  alias: string;
  task: MachineTask;
  onClose: () => void;
}) {
  const slot = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });
  useEffect(() => {
    const parent = slot.current;
    if (!parent) return;
    const id = remoteSetupShellId(alias);
    let detach: (() => void) | undefined;
    let current = true;
    void connectRemoteMachineShell(alias, task, parent, (ok) => {
      // A failure stays on screen to be read.
      if (ok && current) close.current();
    }).then((opened) => {
      if (opened && current) detach = attachRemoteShell(id, parent);
    });
    return () => {
      current = false;
      detach?.();
      forgetRemoteShell(id);
    };
  }, [alias, task]);

  return (
    <div className="grid min-w-0 gap-1">
      {task.kind === "copyKey" && (
        <p className="text-meta text-muted-foreground">
          {copy.ssh.copyKeyHint}
        </p>
      )}
      <div className="h-52 overflow-hidden rounded-md bg-background p-2">
        <div ref={slot} className="size-full" />
      </div>
      <Button
        size="xs"
        variant="ghost"
        className="justify-self-start"
        onClick={onClose}
      >
        {copy.closeTerminal}
      </Button>
    </div>
  );
}
