import { CornersInIcon, CornersOutIcon } from "@phosphor-icons/react";
import {
  memo,
  type HTMLAttributes,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
  type Ref,
} from "react";

import { CaretUpIcon, MinusIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { cn } from "@/lib/utils";

export type MediaDataAttributes = Record<
  `data-${string}`,
  string | number | boolean | undefined
>;

export interface TeamMediaCardProps {
  ariaLabel: string;
  title: string;
  icon: ReactNode;
  extras?: ReactNode;
  selected: boolean;
  minimized: boolean;
  focused: boolean;
  minimizeLabel: string;
  restoreLabel: string;
  focusLabel: string;
  exitFocusLabel: string;
  rootData?: MediaDataAttributes;
  dragHandleData?: MediaDataAttributes;
  /** The card's root element, for observers that keep the card mounted while minimized or suspended. */
  rootRef?: Ref<HTMLDivElement>;
  onSelect: () => void;
  onToggleMinimized: () => void;
  onToggleFocus: () => void;
  onDragStart: (event: ReactPointerEvent<HTMLDivElement>) => void;
  children?: ReactNode;
}

/** The shared shell of the Team's media cards: a drag header with minimize/focus controls and a clipped body. */
function TeamMediaCardBase({
  ariaLabel,
  title,
  icon,
  extras,
  selected,
  minimized,
  focused,
  minimizeLabel,
  restoreLabel,
  focusLabel,
  exitFocusLabel,
  rootData,
  dragHandleData,
  rootRef,
  onSelect,
  onToggleMinimized,
  onToggleFocus,
  onDragStart,
  children,
}: TeamMediaCardProps) {
  return (
    <div
      ref={rootRef}
      role="group"
      aria-label={ariaLabel}
      {...(rootData as unknown as HTMLAttributes<HTMLDivElement> | undefined)}
      data-selected={selected ? "true" : undefined}
      tabIndex={0}
      onPointerDown={(event) => event.stopPropagation()}
      onClick={(event) => {
        event.stopPropagation();
        onSelect();
      }}
      onKeyDown={(event) => event.stopPropagation()}
      onKeyUp={(event) => event.stopPropagation()}
      onWheel={(event) => event.stopPropagation()}
      className={cn(
        "flex size-full min-h-0 flex-col overflow-hidden rounded-lg border bg-card text-ui text-card-foreground shadow-[0_3px_9px_rgb(0_0_0/0.2)]",
        selected
          ? "border-ring/60 ring-1 ring-ring/15"
          : "border-border hover:border-muted-foreground/50",
        focused && "shadow-[0_8px_24px_rgb(0_0_0/0.35)]",
      )}
    >
      <div
        {...(dragHandleData as unknown as
          HTMLAttributes<HTMLDivElement> | undefined)}
        onPointerDown={onDragStart}
        onDoubleClick={(event) => {
          if (
            event.target instanceof Element &&
            event.target.closest("button") !== null
          ) {
            return;
          }
          event.stopPropagation();
          onToggleFocus();
        }}
        className={cn(
          "flex h-8 shrink-0 cursor-grab items-center gap-1.5 border-b border-hairline bg-sidebar px-2 text-nested active:cursor-grabbing",
          minimized && "border-b-0",
        )}
      >
        {icon}
        <span className="min-w-0 flex-1 truncate font-medium">{title}</span>
        {extras}
        <TooltipIconButton
          label={minimized ? restoreLabel : minimizeLabel}
          className="size-6 shrink-0"
          onPointerDown={(event) => event.stopPropagation()}
          onClick={(event) => {
            event.stopPropagation();
            onToggleMinimized();
          }}
        >
          {minimized ? <CaretUpIcon /> : <MinusIcon />}
        </TooltipIconButton>
        <TooltipIconButton
          label={focused ? exitFocusLabel : focusLabel}
          aria-pressed={focused}
          className="size-6 shrink-0"
          onPointerDown={(event) => event.stopPropagation()}
          onClick={(event) => {
            event.stopPropagation();
            onToggleFocus();
          }}
        >
          {focused ? <CornersInIcon /> : <CornersOutIcon />}
        </TooltipIconButton>
      </div>
      {!minimized && children}
    </div>
  );
}

export const TeamMediaCard = memo(TeamMediaCardBase);
