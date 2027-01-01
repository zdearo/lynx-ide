import { useEffect, useState } from "react";
import {
  ArrowLeftIcon,
  CaretDownIcon,
  CaretRightIcon,
  CheckCircleIcon,
  CircleIcon,
  PlusIcon,
} from "@phosphor-icons/react";

import {
  commands,
  type MachineCheck,
  type SshAliasDraft,
  type SshHost,
} from "@/bindings";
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
import { cn } from "@/lib/utils";
import { MachineAccounts } from "@/remote/MachineAccounts";
import { MachineChecks } from "@/remote/MachineChecks";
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
  const [step, setStep] = useState<"setup" | "project">("setup");
  const [check, setCheck] = useState<MachineCheck>();
  const [accounts, setAccounts] = useState(false);

  if (!alias) return <HostPicker onPick={setAlias} onDone={onDone} />;

  const ready = check?.ssh === "ready" && check.tools?.git === "ready";
  const Caret = accounts ? CaretDownIcon : CaretRightIcon;
  return (
    <div className="flex min-h-0 min-w-0 flex-col gap-3">
      <div className="flex items-center gap-2">
        <TooltipIconButton
          label={copy.back}
          size="icon-sm"
          onClick={() => {
            if (step === "project") return setStep("setup");
            setAlias(undefined);
            setCheck(undefined);
            setAccounts(false);
          }}
        >
          <ArrowLeftIcon aria-hidden="true" />
        </TooltipIconButton>
        <span className="min-w-0 flex-1 truncate text-ui font-medium">
          {alias}
        </span>
        <span className="text-meta text-muted-foreground">
          {step === "setup" ? copy.setupStep : copy.project}
        </span>
      </div>
      {step === "project" ? (
        <MachineProjectStep alias={alias} onDone={onDone} />
      ) : (
        <>
          <div className="grid min-h-0 gap-3 overflow-y-auto pr-3 pb-2">
            <MachineChecks key={alias} alias={alias} onCheck={setCheck} />
            {check?.ssh === "ready" && (
              <div className="grid gap-2">
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  aria-expanded={accounts}
                  className="justify-start gap-2"
                  onClick={() => setAccounts((open) => !open)}
                >
                  <Caret aria-hidden="true" />
                  {copy.accounts}
                </Button>
                {accounts && (
                  <MachineAccounts key={`accounts:${alias}`} alias={alias} />
                )}
              </div>
            )}
          </div>
          <div className="flex items-center justify-end gap-3">
            {check && !ready && (
              <span className="text-meta text-muted-foreground">
                {copy.needed}
              </span>
            )}
            <Button
              type="button"
              disabled={!ready}
              onClick={() => setStep("project")}
            >
              {copy.continue}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

/** Where the host is, when its config says more than its name. */
function address({ alias, hostname, user, port }: SshHost) {
  const at = `${user ? `${user}@` : ""}${hostname ?? ""}${port ? `:${port}` : ""}`;
  return at === alias ? "" : at;
}

/** The machines the SSH config names: one goes on to be checked, several are added at once. */
function HostPicker({
  onPick,
  onDone,
}: {
  onPick: (alias: string) => void;
  onDone: () => void;
}) {
  const [query, setQuery] = useState("");
  const [known, setKnown] = useState<SshHost[]>();
  const [chosen, setChosen] = useState<string[]>([]);
  const [draft, setDraft] = useState<SshAliasDraft>();
  const [busy, setBusy] = useState(false);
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
  // Entries whose user is `git` are code hosting, not machines; typing the name still finds them.
  const shown = (known ?? []).filter((host) =>
    needle
      ? `${host.alias} ${address(host)}`.toLowerCase().includes(needle)
      : host.user !== "git",
  );
  const typed =
    value && !known?.some((host) => host.alias === value) ? value : undefined;

  async function addTyped() {
    if (!typed) return;
    setError(undefined);
    try {
      if (draft) onPick(await unwrapRemote(commands.remoteSshAliasAdd(typed)));
      else if (typed.includes("@"))
        setDraft(await unwrapRemote(commands.remoteSshAliasDraft(typed)));
      else onPick(typed);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }

  async function addChosen() {
    if (chosen.length === 1) return onPick(chosen[0]);
    setBusy(true);
    setError(undefined);
    try {
      for (const alias of chosen)
        await useRemoteStore.getState().addHost(alias, alias);
      onDone();
    } catch (failure) {
      setError(errorMessage(failure));
      setBusy(false);
    }
  }

  return (
    <form
      className="grid min-w-0 gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        // Enter takes the exact name typed, else what was typed as a new address.
        if (typed) void addTyped();
        else if (known?.some((host) => host.alias === value)) onPick(value);
        else if (chosen.length) void addChosen();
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
          setDraft(undefined);
        }}
      />
      <p className="text-meta text-muted-foreground">{copy.detected}</p>
      <ul className="grid max-h-64 gap-0.5 overflow-y-auto">
        {shown.map((host) => {
          const added = hosts.some((entry) => entry.alias === host.alias);
          const selected = chosen.includes(host.alias);
          const Icon = selected ? CheckCircleIcon : CircleIcon;
          return (
            <li key={host.alias} className="min-w-0">
              <Button
                type="button"
                variant="ghost"
                aria-pressed={selected}
                disabled={added || busy}
                className={cn(
                  "h-auto min-h-10 w-full justify-start gap-2 px-2 py-1 font-normal",
                  selected && "bg-muted",
                )}
                onClick={() =>
                  setChosen((now) =>
                    selected
                      ? now.filter((alias) => alias !== host.alias)
                      : [...now, host.alias],
                  )
                }
              >
                <Icon
                  aria-hidden="true"
                  weight={selected ? "fill" : "regular"}
                />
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
                {added && (
                  <span className="text-meta text-muted-foreground">
                    {copy.added}
                  </span>
                )}
              </Button>
            </li>
          );
        })}
      </ul>
      {known && shown.length === 0 && !typed && (
        <p className="text-meta text-muted-foreground">
          {value ? copy.noMatch : copy.noDetected}
        </p>
      )}
      {draft && (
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
      <div className="flex justify-end gap-2 empty:hidden">
        {typed && (
          <Button type="submit" variant="outline">
            {draft ? copy.writeAndCheck : copy.newHost(typed)}
          </Button>
        )}
        {chosen.length > 0 && (
          <Button
            type="button"
            disabled={busy}
            onClick={() => void addChosen()}
          >
            {chosen.length === 1 ? copy.continue : copy.addMany(chosen.length)}
          </Button>
        )}
      </div>
    </form>
  );
}
