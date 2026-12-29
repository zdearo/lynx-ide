import { useState } from "react";
import { PlugsIcon, PowerIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import { PlusIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { EmulatorSurface } from "@/emulator/EmulatorSurface";
import {
  useEmulatorStore,
  useWorktreeEmulatorSessions,
} from "@/emulator/emulator-store";
import { useDocumentVisible } from "@/emulator/use-document-visible";
import { errorMessage } from "@/lib/error-message";
import { ExpandSectionButton } from "@/right-panel/ExpandSectionButton";
import { copy } from "@/ui-copy";
import { emulatorCopy } from "@/ui-copy/emulator";
import { useWorkspaceStore } from "@/workspace/workspace-store";

const node = emulatorCopy.emulator.node;

/** The Android emulators of the selected worktree, beside the conversation. */
export function EmulatorSection({ expanded = false }: { expanded?: boolean }) {
  const path = useWorkspaceStore((state) => state.selectedWorktreePath);
  const sessions = useWorktreeEmulatorSessions(path);
  const visible = useDocumentVisible();
  const [picked, setPicked] = useState<string>();
  const session = sessions.find((entry) => entry.id === picked) ?? sessions[0];
  const run = (title: string, action: () => Promise<void>) => () =>
    void action().catch((error: unknown) =>
      toast.error(title, { description: errorMessage(error) }),
    );
  const add = () => path && useEmulatorStore.getState().openAdd(path);
  const store = useEmulatorStore.getState();
  const live =
    session &&
    (session.state === "connected" ||
      session.state === "starting" ||
      session.state === "booting");

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-9 shrink-0 items-center gap-1 px-2">
        {sessions.length > 1 ? (
          <Select value={session?.id} onValueChange={setPicked}>
            <SelectTrigger
              aria-label={copy.rightPanel.emulator.pick}
              className="min-w-0 flex-1"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {sessions.map((entry) => (
                <SelectItem key={entry.id} value={entry.id}>
                  {entry.title || entry.deviceName}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        ) : (
          <span className="min-w-0 flex-1 truncate px-1 text-ui">
            {session && (session.title || session.deviceName)}
          </span>
        )}
        {session && (
          <>
            <TooltipIconButton
              label={node.disconnect}
              onClick={run(node.disconnect, () =>
                store.disconnectSession(session.id),
              )}
            >
              <PlugsIcon />
            </TooltipIconButton>
            <TooltipIconButton
              label={session.managed ? node.stop : node.stopExternal}
              onClick={run(node.stop, () => store.stopSession(session.id))}
            >
              <PowerIcon />
            </TooltipIconButton>
            <TooltipIconButton
              label={copy.rightPanel.emulator.add}
              onClick={add}
            >
              <PlusIcon />
            </TooltipIconButton>
          </>
        )}
        {!expanded && <ExpandSectionButton section="emulator" />}
      </div>
      {!session ? (
        <div className="grid justify-items-center gap-2 px-4 py-6 text-center">
          <p className="max-w-60 text-ui text-muted-foreground">
            {copy.rightPanel.emulator.empty}
          </p>
          <Button size="sm" disabled={!path} onClick={add}>
            {copy.rightPanel.emulator.add}
          </Button>
        </div>
      ) : live ? (
        <div className="flex min-h-0 flex-1 flex-col">
          <EmulatorSurface
            key={session.id}
            session={session}
            active
            visible={visible}
          />
        </div>
      ) : (
        <div className="grid justify-items-center gap-2 px-4 py-6 text-center">
          <p className="text-ui text-muted-foreground">
            {copy.rightPanel.emulator.offline}
          </p>
          <Button
            size="sm"
            onClick={run(node.reconnect, () =>
              session.state === "suspended"
                ? store.resumeSession(session.id)
                : store.reconnectSession(session.id),
            )}
          >
            {node.reconnect}
          </Button>
        </div>
      )}
    </div>
  );
}
