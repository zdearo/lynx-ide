import type { KeyboardEvent } from "react";

import { XIcon } from "@/components/icons/line-icons";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

import type { WorkTab } from "./use-work-tabs";
import type { TabKey } from "./work-area-store";

export function WorkTabs({
  tabs,
  shown,
}: {
  tabs: WorkTab[];
  shown: TabKey | null;
}) {
  function move(event: KeyboardEvent<HTMLDivElement>) {
    const step =
      event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (!step) return;
    const index = tabs.findIndex((tab) => tab.key === shown);
    const next = tabs[(index + step + tabs.length) % tabs.length];
    if (!next) return;
    event.preventDefault();
    next.select();
    document.getElementById(`work-tab-${next.key}`)?.focus();
  }

  return (
    <div
      role="tablist"
      aria-label={copy.workArea.tabs}
      onKeyDown={move}
      className="flex min-w-0 items-center gap-1 overflow-x-auto [scrollbar-width:none]"
    >
      {tabs.map((tab, index) => {
        const active = tab.key === shown;
        // With a view on screen no tab is selected; the first still takes the Tab key.
        const reachable =
          active || (index === 0 && !tabs.some((other) => other.key === shown));
        return (
          <button
            key={tab.key}
            type="button"
            role="tab"
            id={`work-tab-${tab.key}`}
            aria-selected={active}
            aria-keyshortcuts="Delete"
            tabIndex={reachable ? 0 : -1}
            title={tab.title}
            onDoubleClick={tab.pin}
            onClick={(event) => {
              if (
                event.target instanceof Element &&
                event.target.closest("[data-close]")
              )
                tab.close();
              else tab.select();
            }}
            onKeyDown={(event) => {
              if (event.key !== "Delete") return;
              event.preventDefault();
              tab.close();
            }}
            className={cn(
              "group/tab flex h-7 max-w-56 shrink-0 items-center gap-1.5 rounded-md pr-1 pl-2 text-ui [&_svg]:size-3.5 [&_svg]:shrink-0",
              active
                ? "bg-muted text-foreground"
                : "text-muted-foreground hover:bg-muted/50 hover:text-foreground",
            )}
          >
            {tab.icon}
            {tab.inUse && (
              <>
                <span
                  aria-hidden
                  className="size-1.5 shrink-0 rounded-full bg-live"
                />
                <span className="sr-only">{copy.rightPanel.browser.inUse}</span>
              </>
            )}
            <span className={cn("truncate", tab.preview && "italic")}>
              {tab.label}
            </span>
            {tab.preview && (
              <span className="sr-only">{copy.editor.preview}</span>
            )}
            <span
              data-close
              aria-hidden
              title={copy.editor.closeNamed(tab.label)}
              className={cn(
                "grid size-5 shrink-0 place-items-center rounded-md hover:bg-muted",
                !active &&
                  !tab.dirty &&
                  "opacity-0 group-hover/tab:opacity-100 group-focus-visible/tab:opacity-100",
              )}
            >
              {tab.dirty ? (
                <span className="size-1.5 rounded-full bg-foreground" />
              ) : (
                <XIcon />
              )}
            </span>
            {tab.dirty && (
              <span className="sr-only">{copy.editor.unsaved}</span>
            )}
          </button>
        );
      })}
    </div>
  );
}
