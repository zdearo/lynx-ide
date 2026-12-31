import { lazy, Suspense, useState } from "react";
import { GearIcon, QuestionIcon } from "@phosphor-icons/react";

import { botOnScreen, useHomeBotsStore } from "@/bots/home-bots-store";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { waiting, waitingOnBots } from "@/inbox/inbox-items";
import { useInboxItems } from "@/inbox/use-inbox-items";
import { cn } from "@/lib/utils";
import { NAVIGATION_VIEWS } from "@/navigation/navigation-views";
import { useNavigationStore } from "@/navigation/navigation-store";
import { shortcutLabel } from "@/platform-shortcuts";
import { copy } from "@/ui-copy";

const HelpCenter = lazy(() => import("./HelpCenter"));

interface ActivityBarProps {
  wide: boolean;
  /** Whether the side panel is showing, so the active view can say it is pressed. */
  panelVisible: boolean;
}

/** The primary bar: one button per view at the top, settings at the bottom. */
export function ActivityBar({ wide, panelVisible }: ActivityBarProps) {
  const [helpOpen, setHelpOpen] = useState(false);
  const activeView = useNavigationStore((state) => state.activeView);
  const selectView = useNavigationStore((state) => state.selectView);
  const botShown = useHomeBotsStore((state) => state.open);
  const items = useInboxItems();
  const count = waiting(items).length;
  const botCount = waitingOnBots(items).length;
  const setDrawerOpen = useNavigationStore((state) => state.setDrawerOpen);
  const openSettings = useNavigationStore((state) => state.openSettings);

  return (
    <nav
      aria-label={copy.navigation.label}
      className="flex w-[2.875rem] shrink-0 flex-col items-center bg-frame pt-1 pb-1.5 max-[1120px]:w-[2.625rem] max-[1000px]:w-[2.4375rem]"
    >
      <ul className="flex flex-col gap-2">
        {NAVIGATION_VIEWS.filter((view) => !view.inside).map((view) => {
          const fullScreen = view.panel === undefined;
          const holds = NAVIGATION_VIEWS.some(
            (other) => other.id === activeView && other.inside === view.id,
          );
          const pressed =
            (view.id === activeView || holds) && (fullScreen || panelVisible);
          // The inbox lives in Home, so its count is shown there.
          const badge =
            view.id === "projects" ? count : view.id === "bots" ? botCount : 0;
          return (
            <li
              key={view.id}
              // Home is where you work; the rest are tools.
              className={cn(
                "relative",
                view.id === "browsers" &&
                  "before:mx-auto before:mb-2 before:block before:h-px before:w-4 before:bg-border",
              )}
            >
              <TooltipIconButton
                size="icon"
                label={
                  badge > 0
                    ? `${view.label}, ${copy.inbox.count(badge)}`
                    : view.label
                }
                tooltipSide="right"
                aria-pressed={pressed}
                onClick={() => {
                  if (fullScreen) {
                    if (activeView === view.id) return;
                    selectView(view.id, wide);
                    if (!wide) setDrawerOpen(false);
                    return;
                  }
                  selectView(view.id, wide);
                }}
                className={cn(
                  pressed
                    ? "bg-sidebar-accent text-foreground"
                    : "text-muted-foreground hover:text-foreground",
                )}
              >
                <view.icon />
              </TooltipIconButton>
              {badge > 0 && (
                <span
                  aria-hidden
                  className="pointer-events-none absolute -top-1 -right-1 grid h-4 min-w-4 place-items-center rounded-full bg-amber-400 px-1 text-meta font-semibold text-black tabular-nums"
                >
                  {badge > 9 ? "9+" : badge}
                </span>
              )}
            </li>
          );
        })}
      </ul>
      <TooltipIconButton
        size="icon"
        className="mt-auto text-muted-foreground hover:text-foreground"
        label={navigator.language.startsWith("pt") ? "Ajuda" : "Help"}
        tooltipSide="right"
        onClick={() => setHelpOpen(true)}
      >
        <QuestionIcon />
      </TooltipIconButton>
      {helpOpen && (
        <Suspense fallback={null}>
          <HelpCenter
            onOpenChange={setHelpOpen}
            view={activeView}
            bot={botOnScreen(activeView, botShown)}
          />
        </Suspense>
      )}
      <TooltipIconButton
        label={copy.navigation.settings}
        shortcut={shortcutLabel("openSettings")}
        tooltipSide="right"
        onClick={() => openSettings()}
        size="icon"
        className="text-muted-foreground hover:text-foreground"
      >
        <GearIcon />
      </TooltipIconButton>
    </nav>
  );
}
