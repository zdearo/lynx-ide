import { lazy, Suspense, useState } from "react";
import { GearIcon, QuestionIcon } from "@phosphor-icons/react";

import lynxLogo from "../../assets/logo.svg";

import { TooltipIconButton } from "@/components/TooltipIconButton";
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
  const setDrawerOpen = useNavigationStore((state) => state.setDrawerOpen);
  const openSettings = useNavigationStore((state) => state.openSettings);

  return (
    <nav
      aria-label={copy.navigation.label}
      className="flex w-[46px] shrink-0 flex-col items-center border-r border-sidebar-border bg-background pt-2.5 pb-1.5 max-[1120px]:w-[42px] max-[1000px]:w-[39px]"
    >
      <img src={lynxLogo} alt="Lynx" className="mb-4 size-6 shrink-0" />
      <ul className="flex flex-col gap-2">
        {NAVIGATION_VIEWS.map((view) => {
          const fullScreen = view.panel === undefined;
          const pressed =
            view.id === activeView && (fullScreen || panelVisible);
          return (
            <li key={view.id}>
              <TooltipIconButton
                label={view.label}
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
                  "size-[34px]",
                  pressed
                    ? "bg-sidebar-accent text-foreground"
                    : "text-muted-foreground hover:text-foreground",
                )}
              >
                <view.icon className="size-4" />
              </TooltipIconButton>
            </li>
          );
        })}
      </ul>
      <TooltipIconButton
        className="mt-auto size-9 text-muted-foreground hover:text-foreground"
        label={navigator.language.startsWith("pt") ? "Ajuda" : "Help"}
        tooltipSide="right"
        onClick={() => setHelpOpen(true)}
      >
        <QuestionIcon className="size-5" />
      </TooltipIconButton>
      {helpOpen && (
        <Suspense fallback={null}>
          <HelpCenter onOpenChange={setHelpOpen} view={activeView} />
        </Suspense>
      )}
      <TooltipIconButton
        label={copy.navigation.settings}
        shortcut={shortcutLabel("openSettings")}
        tooltipSide="right"
        onClick={() => openSettings()}
        className="size-9 text-muted-foreground hover:text-foreground"
      >
        <GearIcon className="size-5" />
      </TooltipIconButton>
    </nav>
  );
}
