import { useEffect, useState } from "react";
import {
  ArrowSquareOutIcon,
  ChatCircleIcon,
  PlugsConnectedIcon,
  StopIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";

import { commands, type HostSession } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { errorMessage } from "@/lib/error-message";
import { useNavigationStore } from "@/navigation/navigation-store";
import { openHostChat, stopHostChat, useHostChats } from "@/remote/host-chats";
import { useRemoteStore } from "@/remote/remote-ipc";
import { unwrapRemote } from "@/remote/remote-result";
import { openWorktreePreview } from "@/remote/worktree-preview";
import { revealInProject } from "@/inbox/reveal-worktree";
import { useTerminalStore } from "@/terminal/terminal-store";
import { machineCopy as copy } from "@/ui-copy/machines";

const REFRESH_MS = 5000;
const leaveSettings = () => useNavigationStore.getState().closeSettings();

interface HostPort {
  worktree: string;
  name: string;
  port: number;
}

/** Conversations, workers, terminals and ports alive on a host, each with open and stop. */
export function MachineRunning({ hostId }: { hostId: string }) {
  const chats = useHostChats(hostId);
  const tabs = useTerminalStore((s) => s.sessions);
  const [terminals, setTerminals] = useState<HostSession[]>([]);
  const [ports, setPorts] = useState<HostPort[]>([]);
  const [error, setError] = useState<string>();
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let current = true;
    let timer: number | undefined;
    const read = async () => {
      if (document.visibilityState === "visible") {
        try {
          const found = await unwrapRemote(commands.remoteHostSessions(hostId));
          const open: HostPort[] = [];
          for (const item of useRemoteStore.getState().checkouts) {
            if (item.hostId !== hostId) continue;
            const worktree = `lynx-ssh://${item.id}`;
            const listed = await unwrapRemote(
              commands.remoteWorktreePorts(worktree),
            );
            const name = item.checkout.path.split("/").pop() ?? worktree;
            open.push(...listed.map((port) => ({ worktree, name, port })));
          }
          if (!current) return;
          setTerminals(found);
          setPorts(open);
          setError(undefined);
        } catch (failure) {
          if (current) setError(errorMessage(failure));
        }
      }
      // One read at a time: the next waits for this one.
      if (current) timer = window.setTimeout(read, REFRESH_MS);
    };
    void read();
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [hostId, attempt]);

  async function act(run: () => Promise<unknown>) {
    setError(undefined);
    try {
      await run();
      setAttempt((value) => value + 1);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }

  return (
    <div className="grid gap-1">
      {chats.length + terminals.length + ports.length === 0 && (
        <p className="text-meta text-muted-foreground">{copy.nothingRunning}</p>
      )}
      <ul className="grid gap-0.5">
        {chats.map((chat) => (
          <Running
            key={chat.id}
            icon={<ChatCircleIcon aria-hidden="true" />}
            name={chat.title}
            kind={chat.kind === "worker" ? copy.worker : copy.chat}
            detail={chat.waiting ? copy.waiting : copy.working}
            onOpen={() => {
              openHostChat(chat);
              leaveSettings();
            }}
            onStop={() => stopHostChat(chat)}
          />
        ))}
        {terminals.map((terminal) => {
          const tab = tabs.find((entry) => entry.id === terminal.id);
          return (
            <Running
              key={terminal.id}
              icon={<TerminalWindowIcon aria-hidden="true" />}
              name={terminal.cwd}
              kind={copy.terminal}
              detail={copy.usage(terminal.memoryMib, terminal.cpuPercent ?? 0)}
              onOpen={
                tab &&
                (() => {
                  revealInProject(tab.worktreePath, { sessionId: tab.id });
                  leaveSettings();
                })
              }
              onStop={() =>
                void act(() =>
                  unwrapRemote(
                    commands.remoteHostSessionStop(hostId, terminal.id),
                  ),
                )
              }
            />
          );
        })}
        {ports.map((entry) => (
          <Running
            key={`${entry.worktree}:${entry.port}`}
            icon={<PlugsConnectedIcon aria-hidden="true" />}
            name={copy.port(entry.port)}
            kind={entry.name}
            onOpen={() =>
              void act(async () => {
                revealInProject(entry.worktree);
                leaveSettings();
                await openWorktreePreview(entry.worktree, entry.port);
              })
            }
          />
        ))}
      </ul>
      {error && (
        <p role="alert" className="text-meta break-words text-destructive">
          {error}
        </p>
      )}
    </div>
  );
}

function Running({
  icon,
  name,
  kind,
  detail,
  onOpen,
  onStop,
}: {
  icon: React.ReactNode;
  name: string;
  kind: string;
  detail?: string;
  onOpen?: () => void;
  onStop?: () => void;
}) {
  return (
    <li className="flex min-h-7 items-center gap-2 text-ui">
      <span className="text-muted-foreground">{icon}</span>
      <span className="min-w-0 flex-1 truncate" title={name}>
        {name}
      </span>
      <span className="shrink-0 text-meta text-muted-foreground">
        {kind}
        {detail && ` · ${detail}`}
      </span>
      {onOpen && (
        <TooltipIconButton
          size="icon-xs"
          label={`${copy.open} ${name}`}
          onClick={onOpen}
        >
          <ArrowSquareOutIcon aria-hidden="true" />
        </TooltipIconButton>
      )}
      {onStop && (
        <TooltipIconButton
          size="icon-xs"
          label={copy.stopName(name)}
          onClick={onStop}
        >
          <StopIcon aria-hidden="true" />
        </TooltipIconButton>
      )}
    </li>
  );
}
