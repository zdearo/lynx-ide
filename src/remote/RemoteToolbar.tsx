import { useRef, useState } from "react";
import {
  DotsThreeIcon,
  FolderOpenIcon,
  PlugsConnectedIcon,
  SidebarSimpleIcon,
  TrashIcon,
} from "@phosphor-icons/react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { errorMessage } from "@/lib/error-message";
import {
  AddHostDialog,
  ConfirmRemoteAction,
  OpenCheckoutDialog,
  RemoteProblem,
  type RemoteDialogControl,
} from "@/remote/RemoteForms";
import { HostStatus } from "@/remote/RemotePanel";
import type { Checkout, Host } from "@/remote/remote-contract";
import { useRemoteStore } from "@/remote/remote-ipc";
import { checkoutHasDraft } from "@/remote/remote-store";
import { forgetRemoteShell } from "@/remote/remote-terminal";
import { remoteCopy as copy } from "@/ui-copy/remote";

type Action = "openCheckout" | "forgetCheckout" | "forgetHost";

function checkoutName(path: string) {
  return path.split("/").filter(Boolean).at(-1) ?? path;
}

export function RemoteToolbar({
  host,
  checkout,
  hostCheckouts,
  hostsVisible,
  onToggleSidebar,
  onSelectionChange,
}: {
  host: Host | undefined;
  checkout: Checkout | undefined;
  hostCheckouts: Checkout[];
  hostsVisible: boolean;
  onToggleSidebar?: () => void;
  onSelectionChange: () => void;
}) {
  const hosts = useRemoteStore((s) => s.hosts);
  const probe = useRemoteStore((s) => host && s.probes[host.id]);
  const dirtyCheckout = useRemoteStore(
    (s) => !!checkout && checkoutHasDraft(s.documents, checkout.id),
  );
  const dirtyHost = useRemoteStore((s) =>
    hostCheckouts.some((item) => checkoutHasDraft(s.documents, item.id)),
  );
  const [action, setAction] = useState<Action>();
  const [removing, setRemoving] = useState(false);
  const [removeError, setRemoveError] = useState<string>();
  const menuTrigger = useRef<HTMLButtonElement>(null);
  const openingDialog = useRef(false);

  const dialogControl = (target: Action): RemoteDialogControl => ({
    open: action === target,
    onOpenChange(open) {
      if (!open)
        setAction((current) => (current === target ? undefined : current));
    },
    onCloseAutoFocus(event) {
      event.preventDefault();
      menuTrigger.current?.focus();
    },
  });

  const choose = (target: Action) => {
    openingDialog.current = true;
    setAction(target);
  };

  const forgetCheckout = () => {
    if (!checkout || dirtyCheckout || removing) return;
    setRemoveError(undefined);
    setRemoving(true);
    const remote = useRemoteStore.getState();
    void remote
      .forgetCheckout(checkout.id)
      .then(() => {
        if (
          !useRemoteStore
            .getState()
            .checkouts.some((item) => item.id === checkout.id)
        ) {
          forgetRemoteShell(checkout.id);
        }
      })
      .catch((error: unknown) => setRemoveError(errorMessage(error)))
      .finally(() => setRemoving(false));
  };

  const forgetHost = () => {
    if (!host || dirtyHost || removing) return;
    setRemoveError(undefined);
    setRemoving(true);
    const remote = useRemoteStore.getState();
    void remote
      .removeHost(host.id)
      .then(() => {
        if (
          !useRemoteStore.getState().hosts.some((item) => item.id === host.id)
        ) {
          for (const item of hostCheckouts) forgetRemoteShell(item.id);
        }
      })
      .catch((error: unknown) => setRemoveError(errorMessage(error)))
      .finally(() => setRemoving(false));
  };

  return (
    <>
      <header className="flex min-h-11 shrink-0 flex-wrap items-center gap-x-3 gap-y-1.5 border-b border-hairline bg-sidebar px-3 py-1.5">
        <div className="flex shrink-0 items-center gap-2">
          {onToggleSidebar && (
            <TooltipIconButton
              label={hostsVisible ? copy.hideHosts : copy.showHosts}
              onClick={onToggleSidebar}
              aria-expanded={hostsVisible}
            >
              <SidebarSimpleIcon aria-hidden="true" />
            </TooltipIconButton>
          )}
          <h1 className="text-ui font-semibold">{copy.title}</h1>
        </div>
        {host && !hostsVisible && (
          <>
            <Select
              value={host.id}
              onValueChange={(value) => {
                onSelectionChange();
                useRemoteStore.getState().selectHost(value);
              }}
            >
              <SelectTrigger
                aria-label={copy.host}
                size="sm"
                className="max-w-32 min-w-0 sm:max-w-48"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent position="popper" align="start">
                {hosts.map((entry) => (
                  <SelectItem key={entry.id} value={entry.id}>
                    {entry.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <HostStatus phase={probe?.phase ?? "unknown"} />
          </>
        )}

        {checkout && (
          <Select
            value={checkout.id}
            onValueChange={(value) => {
              onSelectionChange();
              useRemoteStore.getState().selectCheckout(value);
            }}
          >
            <SelectTrigger
              aria-label={copy.pickCheckout}
              size="sm"
              title={checkout.checkout.path}
              className="max-w-46 min-w-0 sm:max-w-56"
            >
              <SelectValue>
                <FolderOpenIcon aria-hidden="true" />
                <span className="truncate">
                  {checkoutName(checkout.checkout.path)}
                </span>
              </SelectValue>
            </SelectTrigger>
            <SelectContent
              position="popper"
              align="start"
              className="max-w-[min(30rem,calc(100vw-1.5rem))]"
            >
              {hostCheckouts.map((entry) => (
                <SelectItem
                  key={entry.id}
                  value={entry.id}
                  className="wrap-anywhere font-mono text-nested"
                >
                  {entry.checkout.path}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}

        <div className="ml-auto flex shrink-0 items-center gap-1">
          {!hostsVisible && <AddHostDialog compact={!!host} />}
          {host && (
            <>
              <OpenCheckoutDialog
                key={host.id}
                hostId={host.id}
                hostLabel={host.label}
                control={checkout ? dialogControl("openCheckout") : undefined}
              />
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
                  {checkout && (
                    <DropdownMenuItem onSelect={() => choose("openCheckout")}>
                      <FolderOpenIcon aria-hidden="true" />
                      {copy.openCheckout}
                    </DropdownMenuItem>
                  )}
                  <DropdownMenuItem
                    disabled={probe?.phase === "checking"}
                    onSelect={() =>
                      void useRemoteStore.getState().probe(host.id)
                    }
                  >
                    <PlugsConnectedIcon aria-hidden="true" />
                    {copy.checkHost}
                  </DropdownMenuItem>
                  <DropdownMenuSeparator />
                  {checkout && (
                    <DropdownMenuItem
                      variant="destructive"
                      disabled={removing || dirtyCheckout}
                      onSelect={() => choose("forgetCheckout")}
                    >
                      <TrashIcon aria-hidden="true" />
                      {copy.removeCheckout}
                    </DropdownMenuItem>
                  )}
                  <DropdownMenuItem
                    variant="destructive"
                    disabled={removing || dirtyHost}
                    onSelect={() => choose("forgetHost")}
                  >
                    <TrashIcon aria-hidden="true" />
                    {copy.removeHost}
                  </DropdownMenuItem>
                  {dirtyHost && (
                    <p className="px-1.5 py-1 text-meta text-muted-foreground">
                      {copy.dirtyCheckout}
                    </p>
                  )}
                </DropdownMenuContent>
              </DropdownMenu>
            </>
          )}
        </div>
      </header>

      {host && (
        <>
          {checkout && (
            <ConfirmRemoteAction
              label={copy.removeCheckout}
              title={copy.removeCheckoutTitle}
              description={copy.removeCheckoutDescription}
              disabled={removing || dirtyCheckout}
              onAction={forgetCheckout}
              control={dialogControl("forgetCheckout")}
            />
          )}
          <ConfirmRemoteAction
            label={copy.removeHost}
            title={copy.removeHostTitle}
            description={copy.removeHostDescription}
            disabled={removing || dirtyHost}
            onAction={forgetHost}
            control={dialogControl("forgetHost")}
          />
        </>
      )}
      {probe?.detail && <RemoteProblem message={probe.detail} />}
      {removeError && <RemoteProblem message={removeError} />}
    </>
  );
}
