import { useCallback, useRef, useState } from "react";
import {
  ArrowClockwiseIcon,
  ClipboardTextIcon,
  DotsThreeIcon,
  FolderIcon,
  ImageIcon,
  KeyIcon,
  PlugsConnectedIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import { toast } from "sonner";

import { SegmentedControl } from "@/components/SegmentedControl";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { errorMessage } from "@/lib/error-message";
import { useNavigationStore } from "@/navigation/navigation-store";
import { AddMachineDialog } from "@/remote/AddMachineDialog";
import { useHostChats } from "@/remote/host-chats";
import { HostDot } from "@/remote/MachineBadge";
import { MachineMap } from "@/remote/MachineMap";
import { copyDiagnostics } from "@/remote/machine-diagnostics";
import { MachineChecks } from "@/remote/MachineChecks";
import {
  CopyAccountsDialog,
  RemoveMachineDialog,
  UpdateServerDialog,
} from "@/remote/MachineDialogs";
import { MachineProblem } from "@/remote/MachineProblem";
import { MachineRunning } from "@/remote/MachineRunning";
import { EditServerDirectoryDialog, RemoteProblem } from "@/remote/RemoteForms";
import { RemotePreviewPane } from "@/remote/RemotePreviewPane";
import { RemoteTerminalPane } from "@/remote/RemoteTerminalPane";
import type { Host } from "@/remote/remote-contract";
import { useRemoteStore } from "@/remote/remote-ipc";
import { usePreviewPage, useRemotePolling } from "@/remote/RemotePreviewView";
import { SidebarEntityIcon } from "@/sidebar-icons/SidebarEntityIcon";
import { SidebarIconDialog } from "@/sidebar-icons/SidebarIconDialog";
import { machineCopy } from "@/ui-copy/machines";
import { remoteCopy as copy } from "@/ui-copy/remote";
import { sidebarIconCopy } from "@/ui-copy/sidebar-icons";

type View = "map" | "list";
let lastView: View = "map";
// The map opens a machine only once one is clicked, and remembers it.
let lastPicked = false;
const rememberPick = (picked: boolean) => {
  lastPicked = picked;
};

/** Every machine this app reaches, as a map or a list; one of them opens underneath. */
export function MachinesSettings() {
  const hosts = useRemoteStore((s) => s.hosts);
  const hostList = useRemoteStore((s) => s.hostList);
  const [view, setView] = useState<View>(lastView);
  const selected = useRemoteStore((s) => s.hostId);
  const [closed, setClosed] = useState(false);
  const [picked, setPicked] = useState(lastPicked);
  const open = closed ? null : selected;
  const host = hosts.find((item) => item.id === open);
  useRemotePolling();

  // Previews, terminals and dialogs act on the selected machine.
  const toggle = (id: string) => {
    if (id !== selected) useRemoteStore.getState().selectHost(id);
    const close = view === "map" ? picked && id === open : id === open;
    setClosed(close);
    rememberPick(!close);
    setPicked(!close);
  };

  return (
    <div id="settings-machines" className="grid min-w-0 gap-3">
      <div className="flex items-center justify-between gap-2">
        <SegmentedControl
          label={machineCopy.view}
          options={[
            { value: "map", label: machineCopy.map },
            { value: "list", label: machineCopy.list },
          ]}
          value={view}
          onChange={(next) => {
            lastView = next;
            setView(next);
          }}
        />
        <AddMachineDialog />
      </div>
      {hostList?.phase === "error" && (
        <RemoteProblem message={hostList.error}>
          <Button
            variant="outline"
            size="xs"
            onClick={() => void useRemoteStore.getState().load()}
          >
            {copy.retry}
          </Button>
        </RemoteProblem>
      )}
      {hosts.length === 0 ? (
        <p role="status" className="text-ui text-muted-foreground">
          {hostList?.phase === "loading" ? copy.load : copy.addFirstHost}
        </p>
      ) : view === "map" ? (
        <>
          <MachineMap
            hosts={hosts}
            open={picked ? open : null}
            onToggle={toggle}
          />
          {picked && host && (
            <MachineCard
              key={host.id}
              host={host}
              expanded
              onToggle={() => toggle(host.id)}
            />
          )}
        </>
      ) : (
        <ul className="grid gap-1.5">
          {hosts.map((entry) => (
            <li key={entry.id} className="min-w-0">
              <MachineCard
                host={entry}
                expanded={entry.id === open}
                onToggle={() => toggle(entry.id)}
              />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function MachineName({ host }: { host: Host }) {
  const chats = useHostChats(host.id);
  const waiting = chats.filter((chat) => chat.waiting).length;
  const counts = machineCopy.counts(chats.length - waiting, waiting);
  return (
    <>
      <SidebarEntityIcon kind="host" id={host.id} />
      <span className="grid min-w-0 flex-1 text-left">
        <span title={host.label} className="truncate text-ui font-medium">
          {host.label}
        </span>
        {counts && (
          <span className="truncate text-meta text-muted-foreground">
            {counts}
          </span>
        )}
      </span>
      <HostStatus phase={host.status ?? "offline"} />
    </>
  );
}

function HostStatus({ phase }: { phase: keyof typeof copy.hostPhase }) {
  return (
    <span
      role="status"
      title={copy.hostCheck}
      className="inline-flex shrink-0 items-center gap-1.5 text-meta font-normal text-muted-foreground"
    >
      <HostDot phase={phase} />
      {copy.hostPhase[phase]}
    </span>
  );
}

function MachineCard({
  host,
  expanded,
  onToggle,
}: {
  host: Host;
  expanded: boolean;
  onToggle: () => void;
}) {
  const probe = useRemoteStore((s) => s.probes[host.id]);
  const [confirm, setConfirm] = useState(false);
  const [editingIcon, setEditingIcon] = useState(false);
  const [editingDirectory, setEditingDirectory] = useState(false);
  const [copying, setCopying] = useState(false);
  const [updating, setUpdating] = useState(false);
  const menuTrigger = useRef<HTMLButtonElement>(null);
  const openingDialog = useRef(false);
  const restoreFocus = useCallback((event: Event) => {
    event.preventDefault();
    menuTrigger.current?.focus();
  }, []);

  return (
    <div className="min-w-0 rounded-lg bg-muted/40">
      <div className="flex items-center gap-1 p-1">
        <Button
          variant="ghost"
          aria-expanded={expanded}
          className="h-auto min-h-10 min-w-0 flex-1 justify-start gap-2 px-2 py-1.5 font-normal"
          onClick={onToggle}
        >
          <MachineName host={host} />
        </Button>
        <DropdownMenu modal={false}>
          <DropdownMenuTrigger asChild>
            <TooltipIconButton
              label={copy.actions}
              ref={menuTrigger}
              size="icon-sm"
            >
              <DotsThreeIcon aria-hidden="true" weight="bold" />
            </TooltipIconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent
            align="end"
            className="w-52"
            onCloseAutoFocus={(event) => {
              if (openingDialog.current) {
                event.preventDefault();
                openingDialog.current = false;
              }
            }}
          >
            <DropdownMenuItem
              disabled={probe?.phase === "checking"}
              onSelect={() => void useRemoteStore.getState().probe(host.id)}
            >
              <PlugsConnectedIcon aria-hidden="true" />
              {machineCopy.reconnect}
            </DropdownMenuItem>
            <DropdownMenuItem
              onSelect={() => {
                openingDialog.current = true;
                setCopying(true);
              }}
            >
              <KeyIcon aria-hidden="true" />
              {machineCopy.copy}
            </DropdownMenuItem>
            <DropdownMenuItem
              onSelect={() => {
                openingDialog.current = true;
                setUpdating(true);
              }}
            >
              <ArrowClockwiseIcon aria-hidden="true" />
              {machineCopy.updateServer}
            </DropdownMenuItem>
            <DropdownMenuItem
              onSelect={() =>
                void copyDiagnostics(
                  host.alias,
                  host.status ?? "offline",
                  host.connectionDetail ?? probe?.detail,
                ).then(
                  () => toast.success(machineCopy.diagnosticsCopied),
                  (failure: unknown) => toast.error(errorMessage(failure)),
                )
              }
            >
              <ClipboardTextIcon aria-hidden="true" />
              {machineCopy.diagnostics}
            </DropdownMenuItem>
            <DropdownMenuItem
              onSelect={() => {
                openingDialog.current = true;
                setEditingIcon(true);
              }}
            >
              <ImageIcon aria-hidden />
              {sidebarIconCopy.change}
            </DropdownMenuItem>
            <DropdownMenuItem
              onSelect={() => {
                openingDialog.current = true;
                setEditingDirectory(true);
              }}
            >
              <FolderIcon aria-hidden="true" />
              {copy.editServerDirectory}
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem
              variant="destructive"
              onSelect={() => {
                openingDialog.current = true;
                setConfirm(true);
              }}
            >
              <TrashIcon aria-hidden="true" />
              {machineCopy.remove}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      {(host?.connectionDetail ?? probe?.detail) && (
        <div className="px-3 pb-3">
          <MachineProblem
            alias={host.alias}
            status={host.status ?? "offline"}
            message={host.connectionDetail ?? probe?.detail ?? ""}
          >
            <Button
              size="xs"
              variant="outline"
              onClick={() => void useRemoteStore.getState().probe(host.id)}
            >
              {machineCopy.reconnect}
            </Button>
          </MachineProblem>
        </div>
      )}
      {expanded && (
        <div className="grid min-w-0 gap-4 px-3 pb-3">
          <Part title={machineCopy.running}>
            <MachineRunning hostId={host.id} />
          </Part>
          <Part title={machineCopy.health}>
            <MachineChecks alias={host.alias} />
          </Part>
          <Part title={copy.preview}>
            <RemotePreviewPane
              hostId={host.id}
              onBeforeOpen={() => usePreviewPage.getState().remember()}
              onOpenPage={(page) => {
                usePreviewPage.setState({ page });
                useNavigationStore.setState({ activeView: "preview" });
                useNavigationStore.getState().closeSettings();
              }}
            />
          </Part>
          <Part title={copy.terminal}>
            <div className="h-72 overflow-hidden rounded-md bg-background">
              <RemoteTerminalPane hostId={host.id} />
            </div>
          </Part>
        </div>
      )}
      {editingDirectory && (
        <EditServerDirectoryDialog
          host={host}
          control={{
            open: editingDirectory,
            onOpenChange: setEditingDirectory,
            onCloseAutoFocus(event) {
              event.preventDefault();
              menuTrigger.current?.focus();
            },
          }}
        />
      )}
      {editingIcon && (
        <SidebarIconDialog
          kind="host"
          id={host.id}
          name={host.label}
          onClose={() => setEditingIcon(false)}
          onRestoreFocus={() => menuTrigger.current?.focus()}
        />
      )}
      <>
        <CopyAccountsDialog
          host={host}
          control={{
            open: copying,
            onOpenChange: setCopying,
            onCloseAutoFocus: restoreFocus,
          }}
        />
        <UpdateServerDialog
          host={host}
          control={{
            open: updating,
            onOpenChange: setUpdating,
            onCloseAutoFocus: restoreFocus,
          }}
        />
        <RemoveMachineDialog
          host={host}
          control={{
            open: confirm,
            onOpenChange: setConfirm,
            onCloseAutoFocus: restoreFocus,
          }}
        />
      </>
    </div>
  );
}

function Part({
  title,
  children,
}: {
  title: string;
  children: React.ReactNode;
}) {
  return (
    <section aria-label={title} className="grid min-w-0 gap-2">
      <h3 className="text-ui font-semibold">{title}</h3>
      {children}
    </section>
  );
}
