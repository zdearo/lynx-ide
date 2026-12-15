import { MAIN_WINDOW_LABEL } from "@/windows/window-identity";
import { ownerOfClaim, windowInfoOf } from "@/windows/window-ownership";
import type { WindowClaim, WindowInfo } from "@/windows/window-types";

export interface WindowMenuTarget {
  label: string;
  /** Null for the main window; secondary windows carry their number. */
  number: number | null;
  /** Whether this target is the window asking for the menu. */
  current: boolean;
}

export interface WindowMenuModel {
  owner: string;
  ownerNumber: number | null;
  ownerIsMain: boolean;
  /** The claim lives in another window, so that window can be shown. */
  showOwner: boolean;
  /** The claim can go back to the main window. */
  returnToMain: boolean;
  /** Existing windows other than the owner that can take the claim. */
  moveTargets: WindowMenuTarget[];
}

function numberOf(
  windows: readonly WindowInfo[],
  label: string,
): number | null {
  if (label === MAIN_WINDOW_LABEL) return null;
  return windowInfoOf(windows, label)?.number ?? null;
}

/** What the window menu offers for a claim in the current window state. */
export function windowMenuModel(
  claim: WindowClaim,
  currentLabel: string,
  windows: readonly WindowInfo[],
  owner: string = ownerOfClaim(windows, claim),
): WindowMenuModel {
  return {
    owner,
    ownerNumber: numberOf(windows, owner),
    ownerIsMain: owner === MAIN_WINDOW_LABEL,
    showOwner: owner !== currentLabel,
    returnToMain: owner !== MAIN_WINDOW_LABEL,
    moveTargets: windows
      .filter((window) => window.label !== owner)
      .map((window) => ({
        label: window.label,
        number: window.label === MAIN_WINDOW_LABEL ? null : window.number,
        current: window.label === currentLabel,
      })),
  };
}
