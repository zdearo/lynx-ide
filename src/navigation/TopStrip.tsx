import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import { create } from "zustand";

import { WorkspaceSwitcher } from "@/workspace/projects/WorkspaceSwitcher";

import lynxLogo from "../../assets/logo.svg";

/** Where a page puts things in the strip: its own context, the side panel's tools, then the window controls. */
type Slot = "page" | "panel" | "controls";

const useSlots = create<Partial<Record<Slot, HTMLElement | null>>>(() => ({}));

// Module functions keep one identity: a new ref callback on each render would attach and detach for ever.
function attachPage(element: HTMLElement | null) {
  useSlots.setState({ page: element });
}
function attachPanel(element: HTMLElement | null) {
  useSlots.setState({ panel: element });
}
function attachControls(element: HTMLElement | null) {
  useSlots.setState({ controls: element });
}

/**
 * The strip across the top of the window: the logo over the rail, then what the page on screen puts there.
 * A secondary window has no rail, and leads with what it holds instead.
 */
export function TopStrip({ lead }: { lead?: ReactNode }) {
  return (
    <div className="flex h-11 shrink-0 items-center gap-2 pr-1.5 max-[580px]:px-1.5 max-[580px]:[&:not(:has(button))]:hidden">
      {lead ?? (
        <>
          <div className="-mr-2 grid w-[2.875rem] shrink-0 place-items-center max-[1120px]:w-[2.625rem] max-[1000px]:w-[2.4375rem] max-[580px]:hidden">
            <img src={lynxLogo} alt="Lynx" className="size-6" />
          </div>
          <WorkspaceSwitcher />
        </>
      )}
      <div
        ref={attachPage}
        className="flex h-full min-w-0 flex-1 items-center gap-3 max-[1120px]:gap-1.5"
      />
      <div ref={attachPanel} className="flex shrink-0 items-center gap-1" />
      <div ref={attachControls} className="flex min-w-0 items-center gap-1" />
    </div>
  );
}

export function TopStripContent({
  slot,
  children,
}: {
  slot: Slot;
  children: ReactNode;
}) {
  const element = useSlots((state) => state[slot]);
  return element ? createPortal(children, element) : null;
}
