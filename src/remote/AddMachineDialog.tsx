import { useEffect, useRef, useState } from "react";
import {
  ArrowLeftIcon,
  CheckCircleIcon,
  CircleNotchIcon,
  DesktopTowerIcon,
  PlusIcon,
} from "@phosphor-icons/react";

import { commands, type SshHost } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { errorMessage } from "@/lib/error-message";
import { MachineChecks } from "@/remote/MachineChecks";
import { MachineProblem } from "@/remote/MachineProblem";
import { MachineProjectStep } from "@/remote/MachineProjectStep";
import { useRemoteStore } from "@/remote/remote-ipc";
import { unwrapRemote } from "@/remote/remote-result";
import { machineCopy as copy } from "@/ui-copy/machines";

export function AddMachineDialog({ compact = false }: { compact?: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        {compact ? (
          <TooltipIconButton label={copy.add} size="icon-sm">
            <PlusIcon aria-hidden="true" />
          </TooltipIconButton>
        ) : (
          <Button variant="outline" size="sm">
            <PlusIcon aria-hidden="true" />
            {copy.add}
          </Button>
        )}
      </DialogTrigger>
      <DialogContent className="flex max-h-[calc(100dvh-2rem)] flex-col sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>{copy.add}</DialogTitle>
        </DialogHeader>
        {open && <AddMachine onDone={() => setOpen(false)} />}
      </DialogContent>
    </Dialog>
  );
}

function AddMachine({ onDone }: { onDone: () => void }) {
  const [alias, setAlias] = useState<string>();
  if (!alias) return <HostPicker onPick={setAlias} />;
  return (
    <Connect alias={alias} onBack={() => setAlias(undefined)} onDone={onDone} />
  );
}

/** Goes on by itself; it only stops at what the person has to solve. */
function Connect({
  alias,
  onBack,
  onDone,
}: {
  alias: string;
  onBack: () => void;
  onDone: () => void;
}) {
  const [phase, setPhase] = useState<"check" | "connect" | "done">("check");
  const [error, setError] = useState<string>();
  const running = useRef(false);

  async function connect() {
    if (running.current) return;
    running.current = true;
    setPhase("connect");
    setError(undefined);
    try {
      const remote = useRemoteStore.getState();
      const host =
        remote.hosts.find((entry) => entry.alias === alias) ??
        (await remote.addHost(alias, alias));
      // Connecting is what installs the server on the host.
      await useRemoteStore.getState().probe(host.id);
      const probed = useRemoteStore.getState().probes[host.id];
      if (probed?.phase === "offline") setError(probed.detail);
      else setPhase("done");
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      running.current = false;
    }
  }

  return (
    <div className="flex min-h-0 min-w-0 flex-col gap-3">
      <div className="flex items-center gap-2">
        {phase === "check" && (
          <TooltipIconButton label={copy.back} size="icon-sm" onClick={onBack}>
            <ArrowLeftIcon aria-hidden="true" />
          </TooltipIconButton>
        )}
        <span className="min-w-0 flex-1 truncate text-ui font-medium">
          {alias}
        </span>
        {phase === "done" && (
          <span
            role="status"
            className="flex items-center gap-1 text-meta text-muted-foreground"
          >
            <CheckCircleIcon
              aria-hidden="true"
              weight="fill"
              className="text-live"
            />
            {copy.connected}
          </span>
        )}
      </div>
      {phase === "check" && (
        <div className="min-h-0 overflow-y-auto pr-3 pb-2">
          <MachineChecks
            alias={alias}
            onCheck={(check) => {
              if (check?.ssh === "ready" && check.tools?.git === "ready")
                void connect();
            }}
          />
        </div>
      )}
      {phase === "connect" &&
        (error ? (
          <MachineProblem
            alias={alias}
            status="connection failed"
            message={error}
          >
            <Button size="xs" variant="outline" onClick={() => void connect()}>
              {copy.retry}
            </Button>
          </MachineProblem>
        ) : (
          <p
            role="status"
            className="flex min-h-7 items-center gap-2 text-ui text-muted-foreground"
          >
            <CircleNotchIcon
              aria-hidden="true"
              className="motion-safe:animate-spin"
            />
            {copy.connecting}
          </p>
        ))}
      {phase === "done" && <MachineProjectStep alias={alias} onDone={onDone} />}
    </div>
  );
}

/** Where the host is, when its config says more than its name. */
function address({ alias, hostname, user, port }: SshHost) {
  const at = `${user ? `${user}@` : ""}${hostname ?? ""}${port ? `:${port}` : ""}`;
  return at === alias ? "" : at;
}

/** One click on a machine the SSH config names, or Enter on what was typed, connects it. */
function HostPicker({ onPick }: { onPick: (alias: string) => void }) {
  const [query, setQuery] = useState("");
  const [known, setKnown] = useState<SshHost[]>();
  const [draft, setDraft] = useState<{ target: string; block: string }>();
  const [error, setError] = useState<string>();
  const hosts = useRemoteStore((state) => state.hosts);

  useEffect(() => {
    let current = true;
    unwrapRemote(commands.remoteSshHosts()).then(
      (next) => current && setKnown(next),
      (failure: unknown) => {
        if (!current) return;
        setKnown([]);
        setError(errorMessage(failure));
      },
    );
    return () => {
      current = false;
    };
  }, []);

  const value = query.trim();
  const needle = value.toLowerCase();
  const added = (alias: string) => hosts.some((host) => host.alias === alias);
  // Entries whose user is `git` are code hosting, not machines; typing the name still finds them.
  const shown = (known ?? []).filter(
    (host) =>
      !added(host.alias) &&
      (needle
        ? `${host.alias} ${address(host)}`.toLowerCase().includes(needle)
        : host.user !== "git"),
  );
  const typed =
    value && !added(value) && !known?.some((host) => host.alias === value)
      ? value
      : undefined;
  const target = typed?.includes("@") ? typed : undefined;

  // What an address would write to the config is shown before Enter writes it.
  useEffect(() => {
    if (!target) return;
    let current = true;
    unwrapRemote(commands.remoteSshAliasDraft(target)).then(
      (next) => current && setDraft({ target, block: next.block }),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [target]);

  async function addTyped() {
    if (!typed) return;
    if (!target) return onPick(typed);
    setError(undefined);
    try {
      onPick(await unwrapRemote(commands.remoteSshAliasAdd(target)));
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }

  return (
    <form
      className="grid min-w-0 gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        const match =
          shown.find((host) => host.alias === value) ??
          (value && shown.length === 1 ? shown[0] : undefined);
        if (match) onPick(match.alias);
        else void addTyped();
      }}
    >
      <Input
        aria-label={copy.host}
        autoFocus
        spellCheck={false}
        autoCapitalize="none"
        autoComplete="off"
        maxLength={320}
        placeholder={copy.hostPlaceholder}
        value={query}
        onChange={(event) => {
          setQuery(event.target.value);
          setError(undefined);
        }}
      />
      <ul className="grid max-h-64 gap-0.5 overflow-y-auto empty:hidden">
        {shown.map((host) => (
          <li key={host.alias} className="min-w-0">
            <Button
              type="button"
              variant="ghost"
              className="h-auto min-h-10 w-full justify-start gap-2 px-2 py-1 font-normal"
              onClick={() => onPick(host.alias)}
            >
              <DesktopTowerIcon aria-hidden="true" />
              <span className="grid min-w-0 flex-1 text-left">
                <span className="truncate text-ui font-medium">
                  {host.alias}
                </span>
                {address(host) && (
                  <span className="truncate font-mono text-nested text-muted-foreground">
                    {address(host)}
                  </span>
                )}
              </span>
            </Button>
          </li>
        ))}
      </ul>
      {known && shown.length === 0 && !typed && (
        <p className="text-meta text-muted-foreground">
          {added(value) ? copy.added : value ? copy.noMatch : copy.noDetected}
        </p>
      )}
      {target && draft?.target === target && (
        <div className="grid gap-1">
          <p className="text-meta text-muted-foreground">{copy.willWrite}</p>
          <pre className="overflow-x-auto rounded-md bg-muted px-3 py-2 font-mono text-nested">
            {draft.block}
          </pre>
        </div>
      )}
      {error && (
        <p role="alert" className="text-meta break-words text-destructive">
          {error}
        </p>
      )}
      {typed && (
        <Button type="submit" variant="outline" className="justify-self-end">
          {copy.connectTo(typed)}
        </Button>
      )}
    </form>
  );
}
