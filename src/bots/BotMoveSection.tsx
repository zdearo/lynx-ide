import { useEffect, useState } from "react";
import { toast } from "sonner";

import { commands, type RemoteHost } from "@/bindings";
import { useBotsStore } from "@/bots/bots-store";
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
import { unwrap } from "@/lib/ipc-result";
import { unwrapRemote } from "@/remote/remote-result";
import { copy } from "@/ui-copy";

const HERE = "local";

/** Which machine the bot lives on, and moving it to another. */
export function BotMoveSection({
  botId,
  name,
  disabled,
}: {
  botId: string;
  name: string;
  disabled: boolean;
}) {
  const text = copy.bots.details.move;
  const current = botId.split("@")[1] ?? HERE;
  const [hosts, setHosts] = useState<RemoteHost[]>([]);
  const [target, setTarget] = useState(current);
  const [asking, setAsking] = useState(false);
  const [moving, setMoving] = useState(false);
  const [unfinished, setUnfinished] = useState(false);
  const placeName = (id: string) =>
    hosts.find((host) => host.id === id)?.label ?? text.here;

  useEffect(() => {
    let live = true;
    void unwrapRemote(commands.remoteHosts()).then(
      (found) => live && setHosts(found),
      () => {},
    );
    void unwrap(commands.botsMoveState(botId)).then(
      (found) => live && setUnfinished(found),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [botId]);

  async function run(to: string) {
    setMoving(true);
    try {
      await useBotsStore.getState().move(botId, to === HERE ? null : to);
      setUnfinished(false);
    } catch (error) {
      toast.error(text.failed, { description: errorMessage(error) });
      setUnfinished(
        await unwrap(commands.botsMoveState(botId)).catch(() => false),
      );
    } finally {
      setMoving(false);
    }
  }

  // With no host there is nowhere to go, unless the bot is on one.
  if (hosts.length === 0 && current === HERE && !unfinished) return null;

  return (
    <div className="grid gap-1.5 border-t border-border/50 py-3">
      <span className="text-meta text-muted-foreground">{text.title}</span>
      <div className="flex items-center gap-2">
        <Select value={target} onValueChange={setTarget} disabled={moving}>
          <SelectTrigger aria-label={text.title} className="min-w-0 flex-1">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={HERE}>{text.here}</SelectItem>
            {hosts.map((host) => (
              <SelectItem key={host.id} value={host.id}>
                {host.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Button
          variant="outline"
          disabled={disabled || moving || target === current}
          onClick={() => setAsking(true)}
        >
          {text.move}
        </Button>
      </div>
      {unfinished && (
        <div className="flex items-center justify-between gap-2">
          <p role="status" className="text-meta text-muted-foreground">
            {text.unfinished}
          </p>
          <Button
            variant="outline"
            size="sm"
            disabled={moving}
            onClick={() => void run(current)}
          >
            {text.cancel}
          </Button>
        </div>
      )}
      <AlertDialog open={asking} onOpenChange={setAsking}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {text.confirmTitle(name, placeName(target))}
            </AlertDialogTitle>
            <AlertDialogDescription>{text.body}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{copy.bots.details.cancel}</AlertDialogCancel>
            <AlertDialogAction onClick={() => void run(target)}>
              {text.move}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}
