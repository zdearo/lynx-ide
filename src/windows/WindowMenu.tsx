import {
  ArrowBendUpLeftIcon,
  ArrowsOutIcon,
  EyeIcon,
  MonitorIcon,
} from "@phosphor-icons/react";
import { useState, type ComponentType, type ReactNode } from "react";
import { toast } from "sonner";

import {
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
} from "@/components/ui/context-menu";
import {
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
} from "@/components/ui/dropdown-menu";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";
import { WindowOwnerBadge } from "@/windows/WindowOwnerBadge";
import { MAIN_WINDOW_LABEL } from "@/windows/window-identity";
import {
  windowMenuModel,
  type WindowMenuModel,
  type WindowMenuTarget,
} from "@/windows/window-menu-model";
import { useWindowOwnerInContext } from "@/windows/use-window-ownership";
import { useWindowStore } from "@/windows/window-store";
import type { WindowClaim } from "@/windows/window-types";

export type WindowMenuVariant = "dropdown" | "context";

interface EntryProps {
  children: ReactNode;
  disabled?: boolean;
  onSelect?: () => void;
}

function ContextEntry({ children, disabled, onSelect }: EntryProps) {
  return (
    <ContextMenuItem disabled={disabled} onSelect={onSelect}>
      {children}
    </ContextMenuItem>
  );
}

function DropdownEntry({ children, disabled, onSelect }: EntryProps) {
  return (
    <DropdownMenuItem disabled={disabled} onSelect={onSelect}>
      {children}
    </DropdownMenuItem>
  );
}

function targetLabel(
  target: Pick<WindowMenuTarget, "label" | "number">,
): string {
  if (target.number !== null) return copy.windows.windowNumber(target.number);
  return target.label === MAIN_WINDOW_LABEL
    ? copy.windows.mainWindow
    : target.label;
}

function showLabel(model: WindowMenuModel): string {
  if (model.ownerIsMain) return copy.windows.showMainWindow;
  if (model.ownerNumber !== null)
    return copy.windows.showWindow(model.ownerNumber);
  return copy.windows.showWindowLabel(model.owner);
}

function WindowMenuItems({
  claim,
  variant,
}: {
  claim: WindowClaim;
  variant: WindowMenuVariant;
}) {
  const currentLabel = useWindowStore((state) => state.label);
  const windows = useWindowStore((state) => state.windows);
  const owner = useWindowOwnerInContext(claim);
  const [busy, setBusy] = useState(false);
  const model = windowMenuModel(claim, currentLabel, windows, owner);
  const Entry: ComponentType<EntryProps> =
    variant === "context" ? ContextEntry : DropdownEntry;

  async function run(task: () => Promise<void>, failure: string) {
    if (busy) return;
    setBusy(true);
    try {
      await task();
    } catch (error) {
      toast.error(failure, { description: errorMessage(error) });
    } finally {
      setBusy(false);
    }
  }

  function move(target?: string) {
    void run(
      () => useWindowStore.getState().move(claim, target),
      copy.windows.moveFailed,
    );
  }

  function show(label: string) {
    void run(
      () => useWindowStore.getState().focus(label),
      copy.windows.showFailed,
    );
  }

  const targets = model.moveTargets.map((target) => (
    <Entry
      key={target.label}
      disabled={busy}
      onSelect={() => move(target.label)}
    >
      {targetLabel(target)}
    </Entry>
  ));

  return (
    <>
      <Entry disabled={busy} onSelect={() => move()}>
        <ArrowsOutIcon aria-hidden />
        {copy.windows.openInNewWindow}
      </Entry>
      {model.moveTargets.length > 0 &&
        (variant === "context" ? (
          <ContextMenuSub>
            <ContextMenuSubTrigger>
              <MonitorIcon aria-hidden />
              {copy.windows.moveToWindow}
            </ContextMenuSubTrigger>
            <ContextMenuSubContent className="min-w-44">
              {targets}
            </ContextMenuSubContent>
          </ContextMenuSub>
        ) : (
          <DropdownMenuSub>
            <DropdownMenuSubTrigger>
              <MonitorIcon aria-hidden />
              {copy.windows.moveToWindow}
            </DropdownMenuSubTrigger>
            <DropdownMenuSubContent className="min-w-44">
              {targets}
            </DropdownMenuSubContent>
          </DropdownMenuSub>
        ))}
      {(model.showOwner || model.returnToMain) &&
        (variant === "context" ? (
          <ContextMenuSeparator />
        ) : (
          <DropdownMenuSeparator />
        ))}
      {model.showOwner && (
        <Entry disabled={busy} onSelect={() => show(model.owner)}>
          <EyeIcon aria-hidden />
          {showLabel(model)}
        </Entry>
      )}
      {model.returnToMain && (
        <Entry disabled={busy} onSelect={() => move(MAIN_WINDOW_LABEL)}>
          <ArrowBendUpLeftIcon aria-hidden />
          {copy.windows.returnToMain}
        </Entry>
      )}
    </>
  );
}

/** The window actions as a submenu, for a dropdown menu or a context menu. */
export function WindowMenu({
  claim,
  variant = "dropdown",
}: {
  claim: WindowClaim;
  variant?: WindowMenuVariant;
}) {
  if (variant === "context") {
    return (
      <ContextMenuSub>
        <ContextMenuSubTrigger>
          <MonitorIcon aria-hidden />
          {copy.windows.menu}
        </ContextMenuSubTrigger>
        <ContextMenuSubContent className="min-w-44">
          <WindowMenuItems claim={claim} variant="context" />
        </ContextMenuSubContent>
      </ContextMenuSub>
    );
  }
  return (
    <DropdownMenuSub>
      <DropdownMenuSubTrigger>
        <MonitorIcon aria-hidden />
        {copy.windows.menu}
      </DropdownMenuSubTrigger>
      <DropdownMenuSubContent className="min-w-44">
        <WindowMenuItems claim={claim} variant="dropdown" />
      </DropdownMenuSubContent>
    </DropdownMenuSub>
  );
}

/** The window actions laid out directly in a context menu, without a submenu. */
export function WindowMenuEntries({
  claim,
  variant = "context",
}: {
  claim: WindowClaim;
  variant?: WindowMenuVariant;
}) {
  return <WindowMenuItems claim={claim} variant={variant} />;
}

/** The window marker for a claim, hidden when the claim lives in this window. */
export function WindowClaimOwnerBadge({
  claim,
  className,
}: {
  claim: WindowClaim;
  className?: string;
}) {
  const owner = useWindowOwnerInContext(claim);
  const label = useWindowStore((state) => state.label);
  return (
    <WindowOwnerBadge
      owner={owner === label ? null : owner}
      className={className}
    />
  );
}
