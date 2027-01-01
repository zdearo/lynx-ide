import { useEffect, useId, useState } from "react";
import { toast } from "sonner";

import { commands, type Account } from "@/bindings";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { errorMessage } from "@/lib/error-message";
import { unwrapRemote } from "@/remote/remote-result";
import { machineCopy as copy } from "@/ui-copy/machines";

/** The accounts of this computer. Nothing is picked until the person picks it. */
export function MachineAccounts({
  alias,
  onCopied,
}: {
  alias: string;
  onCopied?: () => void;
}) {
  const id = useId();
  const [found, setFound] = useState<Account[]>();
  const [picked, setPicked] = useState<Account[]>([]);
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();

  useEffect(() => {
    let current = true;
    unwrapRemote(commands.remoteAccountsLocal()).then(
      (accounts) => current && setFound(accounts),
      (failure: unknown) => current && setError(errorMessage(failure)),
    );
    return () => {
      current = false;
    };
  }, []);

  const needsToken = picked.includes("claude") && !token.trim();

  async function send() {
    setBusy(true);
    setError(undefined);
    try {
      const failed = await unwrapRemote(
        commands.remoteAccountsCopy(
          alias,
          picked.map((account) => ({
            account,
            token: account === "claude" ? token.trim() : null,
          })),
        ),
      );
      if (failed.length > 0) {
        setError(
          copy.copyFailed(
            failed.map((account) => copy.account[account]).join(", "),
          ),
        );
        return;
      }
      setPicked([]);
      setToken("");
      toast.success(copy.copied);
      onCopied?.();
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setBusy(false);
    }
  }

  return (
    <fieldset className="grid gap-2" disabled={busy}>
      <legend className="sr-only">{copy.accounts}</legend>
      <p className="text-meta text-muted-foreground">{copy.accountsHint}</p>
      {found?.length === 0 && (
        <p className="text-meta text-muted-foreground">{copy.accountsNone}</p>
      )}
      {found?.map((account) => (
        <label
          key={account}
          className="flex min-h-7 items-center justify-between gap-2 text-ui"
        >
          {copy.account[account]}
          <Switch
            checked={picked.includes(account)}
            onCheckedChange={(checked) =>
              setPicked((own) =>
                checked
                  ? [...own, account]
                  : own.filter((entry) => entry !== account),
              )
            }
          />
        </label>
      ))}
      {picked.includes("claude") && (
        <div className="grid gap-1">
          <label htmlFor={id} className="text-meta text-muted-foreground">
            {copy.claudeToken}
          </label>
          <Input
            id={id}
            type="password"
            autoComplete="off"
            value={token}
            onChange={(event) => setToken(event.target.value)}
          />
        </div>
      )}
      {error && (
        <p role="alert" className="text-meta break-words text-destructive">
          {error}
        </p>
      )}
      {picked.length > 0 && (
        <Button
          type="button"
          size="sm"
          className="justify-self-start"
          disabled={needsToken}
          onClick={() => void send()}
        >
          {copy.copy}
        </Button>
      )}
    </fieldset>
  );
}
