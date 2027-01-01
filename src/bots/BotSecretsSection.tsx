import { useEffect, useState } from "react";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { XIcon } from "@/components/icons/line-icons";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

export function BotSecretsSection({ botId }: { botId: string }) {
  return <Keys key={botId} botId={botId} />;
}

function Keys({ botId }: { botId: string }) {
  const [names, setNames] = useState<string[]>([]);
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const text = copy.bots.secrets;

  useEffect(() => {
    let current = true;
    unwrap(commands.botsSecrets(botId))
      .then((found) => {
        if (current) setNames(found);
      })
      .catch((error: unknown) => {
        if (current) {
          toast.error(text.failed, { description: errorMessage(error) });
        }
      });
    return () => {
      current = false;
    };
  }, [botId, text.failed]);

  async function save(key: string, secret: string | null) {
    try {
      setNames(await unwrap(commands.botsSecretSet(botId, key, secret)));
      if (secret !== null) {
        setName("");
        setValue("");
      }
    } catch (error) {
      toast.error(text.failed, { description: errorMessage(error) });
    }
  }

  return (
    <section aria-label={text.title} className="flex flex-col gap-2">
      <h3 className="text-ui font-medium">{text.title}</h3>
      {names.map((saved) => (
        <div key={saved} className="flex items-center gap-2">
          <span className="min-w-0 flex-1 truncate font-mono text-meta">
            {saved}
          </span>
          <TooltipIconButton
            label={text.remove(saved)}
            size="icon-xs"
            onClick={() => void save(saved, null)}
          >
            <XIcon />
          </TooltipIconButton>
        </div>
      ))}
      <form
        className="flex gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (name && value) void save(name, value);
        }}
      >
        <Input
          aria-label={text.name}
          placeholder={text.name}
          value={name}
          spellCheck={false}
          autoComplete="off"
          onChange={(event) => setName(event.target.value.toUpperCase())}
        />
        <Input
          aria-label={text.value}
          placeholder={text.value}
          type="password"
          value={value}
          autoComplete="off"
          onChange={(event) => setValue(event.target.value)}
        />
        <Button type="submit" size="sm" disabled={!name || !value}>
          {text.add}
        </Button>
      </form>
    </section>
  );
}
