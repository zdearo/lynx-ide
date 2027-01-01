import type { ReactNode } from "react";

import lynxLogo from "../../assets/logo.svg";

/** The faint mark over an empty centre; `children` names the screen. */
export function LynxMark({ children }: { children: ReactNode }) {
  return (
    <div className="flex items-center justify-center gap-4 pb-6 opacity-15">
      {children}
      <img src={lynxLogo} alt="" className="size-16 grayscale" />
      {/* Decoration, so it is drawn by CSS and is not text to be read. */}
      <span
        aria-hidden
        className="text-6xl font-semibold tracking-tight before:content-['Lynx']"
      />
    </div>
  );
}
